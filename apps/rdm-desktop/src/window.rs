//! 无边框窗口的 Windows 原生集成：Win11 DWM 圆角/边框、托盘隐藏恢复与干净退出。

use eframe::egui::{self, Color32, Rect};

pub const MAIN_WINDOW_TITLE: &str = "RDM";

#[cfg(target_os = "windows")]
static SAVED_WINDOW_RECT: std::sync::Mutex<Option<(i32, i32, i32, i32)>> =
    std::sync::Mutex::new(None);

#[cfg(target_os = "windows")]
fn find_own_window(title: &str) -> isize {
    use std::ffi::c_void;
    type Hwnd = *mut c_void;
    type EnumProc = unsafe extern "system" fn(Hwnd, isize) -> i32;

    struct SearchCtx<'a> {
        target_pid: u32,
        target_title: &'a str,
        found: isize,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcessId() -> u32;
    }
    #[link(name = "user32")]
    extern "system" {
        fn EnumWindows(cb: EnumProc, lparam: isize) -> i32;
        fn GetWindowThreadProcessId(hwnd: Hwnd, pid: *mut u32) -> u32;
        fn GetWindowTextW(hwnd: Hwnd, buf: *mut u16, max_count: i32) -> i32;
    }

    unsafe extern "system" fn enum_cb(hwnd: Hwnd, lparam: isize) -> i32 {
        let ctx = &mut *(lparam as *mut SearchCtx<'_>);
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == ctx.target_pid {
            let mut buf = [0u16; 256];
            let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
            if len > 0 {
                let text = String::from_utf16_lossy(&buf[..len as usize]);
                if text == ctx.target_title {
                    ctx.found = hwnd as isize;
                    return 0;
                }
            }
        }
        1
    }

    unsafe {
        let mut ctx = SearchCtx {
            target_pid: GetCurrentProcessId(),
            target_title: title,
            found: 0,
        };
        let _ = EnumWindows(enum_cb, (&mut ctx as *mut SearchCtx<'_>) as isize);
        ctx.found
    }
}

#[cfg(target_os = "windows")]
fn apply_win11_rounded_corners_to(hwnd: isize, round: bool) -> bool {
    use std::ffi::c_void;
    if hwnd == 0 {
        return false;
    }
    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: *mut c_void,
            dw_attribute: u32,
            pv_attribute: *const c_void,
            cb_attribute: u32,
        ) -> i32;
    }
    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    const DWMWCP_DONOTROUND: u32 = 1;
    const DWMWCP_ROUND: u32 = 2;
    let pref: u32 = if round {
        DWMWCP_ROUND
    } else {
        DWMWCP_DONOTROUND
    };
    unsafe {
        DwmSetWindowAttribute(
            hwnd as *mut c_void,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&pref as *const u32).cast::<c_void>(),
            std::mem::size_of::<u32>() as u32,
        ) == 0
    }
}

/// 优先启用 Windows 11 原生 DWM 圆角与柔和阴影，Win10 回退到 `CreateRoundRectRgn`。
/// 返回 `true` 时表示 Win11 DWM 已接管外边框和圆角。
pub fn ensure_main_window_region(
    is_maximized: bool,
    radius_points: f32,
    border_col: Color32,
    bg_col: Color32,
    ppp: f32,
) -> bool {
    #[cfg(target_os = "windows")]
    {
        use std::ffi::c_void;
        use std::sync::atomic::{AtomicIsize, Ordering};

        static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);
        static WIN11_APPLIED: std::sync::Mutex<Option<(bool, u32, u32)>> =
            std::sync::Mutex::new(None);
        static WIN10_APPLIED: std::sync::Mutex<Option<(i32, i32, i32, bool)>> =
            std::sync::Mutex::new(None);

        #[repr(C)]
        struct WinRect {
            left: i32,
            top: i32,
            right: i32,
            bottom: i32,
        }

        #[link(name = "user32")]
        extern "system" {
            fn GetClientRect(hwnd: isize, rect: *mut WinRect) -> i32;
            fn SetWindowRgn(hwnd: isize, hrgn: isize, redraw: i32) -> i32;
        }
        #[link(name = "gdi32")]
        extern "system" {
            fn CreateRoundRectRgn(x1: i32, y1: i32, x2: i32, y2: i32, w: i32, h: i32) -> isize;
        }
        #[link(name = "dwmapi")]
        extern "system" {
            fn DwmSetWindowAttribute(
                hwnd: *mut c_void,
                dw_attribute: u32,
                pv_attribute: *const c_void,
                cb_attribute: u32,
            ) -> i32;
        }

        let mut hwnd = MAIN_HWND.load(Ordering::Relaxed);
        if hwnd == 0 {
            hwnd = find_own_window(MAIN_WINDOW_TITLE);
            if hwnd == 0 {
                return false;
            }
            MAIN_HWND.store(hwnd, Ordering::Relaxed);
        }

        const DWMWA_BORDER_COLOR: u32 = 34;
        const DWMWA_CAPTION_COLOR: u32 = 35;
        const DWMWA_COLOR_NONE: u32 = 0xFFFF_FFFE;
        let to_colorref = |c: Color32| -> u32 {
            u32::from(c.r()) | (u32::from(c.g()) << 8) | (u32::from(c.b()) << 16)
        };
        let border_ref = if is_maximized {
            DWMWA_COLOR_NONE
        } else {
            to_colorref(border_col)
        };
        let bg_ref = to_colorref(bg_col);

        {
            let applied = WIN11_APPLIED.lock().unwrap_or_else(|p| p.into_inner());
            if *applied == Some((is_maximized, border_ref, bg_ref)) {
                return true;
            }
        }

        if apply_win11_rounded_corners_to(hwnd, !is_maximized) {
            unsafe {
                let _ = DwmSetWindowAttribute(
                    hwnd as *mut c_void,
                    DWMWA_BORDER_COLOR,
                    (&border_ref as *const u32).cast::<c_void>(),
                    std::mem::size_of::<u32>() as u32,
                );
                let _ = DwmSetWindowAttribute(
                    hwnd as *mut c_void,
                    DWMWA_CAPTION_COLOR,
                    (&bg_ref as *const u32).cast::<c_void>(),
                    std::mem::size_of::<u32>() as u32,
                );
            }
            let mut applied = WIN11_APPLIED.lock().unwrap_or_else(|p| p.into_inner());
            *applied = Some((is_maximized, border_ref, bg_ref));
            return true;
        }

        let mut rc = WinRect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if unsafe { GetClientRect(hwnd, &mut rc) } == 0 {
            return false;
        }
        let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
        if w <= 0 || h <= 0 {
            return false;
        }

        let diam = if is_maximized {
            0
        } else {
            (radius_points * 2.0 * ppp).round().max(8.0) as i32
        };

        let mut applied = WIN10_APPLIED.lock().unwrap_or_else(|p| p.into_inner());
        if *applied == Some((w, h, diam, is_maximized)) {
            return false;
        }

        let ok = unsafe {
            if is_maximized {
                SetWindowRgn(hwnd, 0, 1) != 0
            } else {
                let hrgn = CreateRoundRectRgn(0, 0, w + 1, h + 1, diam, diam);
                hrgn != 0 && SetWindowRgn(hwnd, hrgn, 1) != 0
            }
        };
        if ok {
            *applied = Some((w, h, diam, is_maximized));
        }
        false
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (is_maximized, radius_points, border_col, bg_col, ppp);
        false
    }
}

/// 将主窗口隐藏到系统托盘（移出任务栏与屏幕，保留消息循环以便浏览器桥/托盘随时唤醒）。
pub fn hide_window_to_tray() {
    #[cfg(target_os = "windows")]
    {
        #[repr(C)]
        struct WinRect {
            left: i32,
            top: i32,
            right: i32,
            bottom: i32,
        }

        #[link(name = "user32")]
        extern "system" {
            fn GetWindowRect(hwnd: isize, rect: *mut WinRect) -> i32;
            fn GetWindowLongPtrW(hwnd: isize, index: i32) -> isize;
            fn SetWindowLongPtrW(hwnd: isize, index: i32, new_long: isize) -> isize;
            fn SetWindowPos(
                hwnd: isize,
                insert_after: isize,
                x: i32,
                y: i32,
                cx: i32,
                cy: i32,
                flags: u32,
            ) -> i32;
            fn ShowWindow(hwnd: isize, n_cmd_show: i32) -> i32;
        }

        const GWL_EXSTYLE: i32 = -20;
        const WS_EX_TOOLWINDOW: isize = 0x0000_0080;
        const WS_EX_APPWINDOW: isize = 0x0004_0000;
        const SW_HIDE: i32 = 0;
        const SW_SHOWNOACTIVATE: i32 = 4;
        const SWP_NOSIZE: u32 = 0x0001;
        const SWP_NOZORDER: u32 = 0x0004;
        const SWP_NOACTIVATE: u32 = 0x0010;

        let hwnd = find_own_window(MAIN_WINDOW_TITLE);
        if hwnd != 0 {
            unsafe {
                let mut rc = WinRect {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                };
                if GetWindowRect(hwnd, &mut rc) != 0 && rc.left > -10000 && rc.top > -10000 {
                    let w = (rc.right - rc.left).max(860);
                    let h = (rc.bottom - rc.top).max(540);
                    if let Ok(mut guard) = SAVED_WINDOW_RECT.lock() {
                        *guard = Some((rc.left, rc.top, w, h));
                    }
                }
                ShowWindow(hwnd, SW_HIDE);
                let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
                let new_ex = (ex | WS_EX_TOOLWINDOW) & !WS_EX_APPWINDOW;
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new_ex);
                SetWindowPos(
                    hwnd,
                    0,
                    -32000,
                    -32000,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
                ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
        }
    }
}

/// 从系统托盘恢复并置前主窗口。
pub fn restore_main_window() {
    #[cfg(target_os = "windows")]
    {
        #[repr(C)]
        struct WinRect {
            left: i32,
            top: i32,
            right: i32,
            bottom: i32,
        }

        #[link(name = "user32")]
        extern "system" {
            fn GetWindowRect(hwnd: isize, rect: *mut WinRect) -> i32;
            fn GetWindowLongPtrW(hwnd: isize, index: i32) -> isize;
            fn SetWindowLongPtrW(hwnd: isize, index: i32, new_long: isize) -> isize;
            fn SetWindowPos(
                hwnd: isize,
                insert_after: isize,
                x: i32,
                y: i32,
                cx: i32,
                cy: i32,
                flags: u32,
            ) -> i32;
            fn ShowWindow(hwnd: isize, n_cmd_show: i32) -> i32;
            fn SetForegroundWindow(hwnd: isize) -> i32;
            fn BringWindowToTop(hwnd: isize) -> i32;
        }

        const GWL_EXSTYLE: i32 = -20;
        const WS_EX_TOOLWINDOW: isize = 0x0000_0080;
        const WS_EX_APPWINDOW: isize = 0x0004_0000;
        const SW_HIDE: i32 = 0;
        const SW_SHOW: i32 = 5;
        const SW_RESTORE: i32 = 9;
        const SWP_NOZORDER: u32 = 0x0004;

        let hwnd = find_own_window(MAIN_WINDOW_TITLE);
        if hwnd != 0 {
            unsafe {
                let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
                let mut rc = WinRect {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                };
                let _ = GetWindowRect(hwnd, &mut rc);
                let was_tray_hidden =
                    (ex & WS_EX_TOOLWINDOW) != 0 || rc.left < -10000 || rc.top < -10000;

                if was_tray_hidden {
                    ShowWindow(hwnd, SW_HIDE);
                    let new_ex = (ex & !WS_EX_TOOLWINDOW) | WS_EX_APPWINDOW;
                    SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new_ex);
                    let (x, y, w, h) = SAVED_WINDOW_RECT
                        .lock()
                        .ok()
                        .and_then(|g| *g)
                        .unwrap_or((160, 90, 1060, 680));
                    SetWindowPos(hwnd, 0, x, y, w, h, SWP_NOZORDER);
                }
                ShowWindow(hwnd, SW_SHOW);
                ShowWindow(hwnd, SW_RESTORE);
                BringWindowToTop(hwnd);
                SetForegroundWindow(hwnd);
            }
        }
    }
}

/// 无边框窗口 8 方向边缘/四角缩放热区。
pub fn handle_frameless_resize(ctx: &egui::Context, rect: Rect) {
    let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else {
        return;
    };
    let edge = 6.0_f32;
    let corner = 12.0_f32;

    let near_left = pos.x <= rect.left() + edge;
    let near_right = pos.x >= rect.right() - edge;
    let near_top = pos.y <= rect.top() + edge;
    let near_bottom = pos.y >= rect.bottom() - edge;

    let in_left_c = pos.x <= rect.left() + corner;
    let in_right_c = pos.x >= rect.right() - corner;
    let in_top_c = pos.y <= rect.top() + corner;
    let in_bottom_c = pos.y >= rect.bottom() - corner;

    let dir = if (near_left && in_top_c) || (near_top && in_left_c) {
        Some(egui::ResizeDirection::NorthWest)
    } else if (near_right && in_top_c) || (near_top && in_right_c) {
        Some(egui::ResizeDirection::NorthEast)
    } else if (near_left && in_bottom_c) || (near_bottom && in_left_c) {
        Some(egui::ResizeDirection::SouthWest)
    } else if (near_right && in_bottom_c) || (near_bottom && in_right_c) {
        Some(egui::ResizeDirection::SouthEast)
    } else if near_left {
        Some(egui::ResizeDirection::West)
    } else if near_right {
        Some(egui::ResizeDirection::East)
    } else if near_top {
        Some(egui::ResizeDirection::North)
    } else if near_bottom {
        Some(egui::ResizeDirection::South)
    } else {
        None
    };

    if let Some(d) = dir {
        let icon = match d {
            egui::ResizeDirection::NorthWest | egui::ResizeDirection::SouthEast => {
                egui::CursorIcon::ResizeNwSe
            }
            egui::ResizeDirection::NorthEast | egui::ResizeDirection::SouthWest => {
                egui::CursorIcon::ResizeNeSw
            }
            egui::ResizeDirection::West | egui::ResizeDirection::East => {
                egui::CursorIcon::ResizeHorizontal
            }
            egui::ResizeDirection::North | egui::ResizeDirection::South => {
                egui::CursorIcon::ResizeVertical
            }
        };
        ctx.set_cursor_icon(icon);
        if ctx.input(|i| i.pointer.primary_pressed()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(d));
        }
    }
}

/// 在后台下载引擎完成落盘清理后安全终止进程，避免 Windows GL/托盘线程在 DLL detach 阶段卡死。
pub fn hard_exit(code: u32) -> ! {
    #[cfg(target_os = "windows")]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentProcess() -> isize;
            fn TerminateProcess(process: isize, exit_code: u32) -> i32;
        }
        unsafe {
            TerminateProcess(GetCurrentProcess(), code);
        }
    }
    std::process::exit(code as i32)
}
