use gpui_kit::Window;

/// Hide the native window without destroying it (close-to-tray).
pub fn hide_native_window(window: &Window) {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindow};

        if let Ok(handle) = window.window_handle() {
            if let RawWindowHandle::Win32(win) = handle.as_raw() {
                unsafe {
                    ShowWindow(win.hwnd.get() as *mut core::ffi::c_void, SW_HIDE);
                }
            }
        }
    }
    #[cfg(not(windows))]
    {
        window.minimize_window();
    }
}
