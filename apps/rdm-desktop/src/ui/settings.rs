use gpui_kit::component::button::*;
use gpui_kit::component::ActiveTheme;
use gpui_kit::*;

use crate::ui::root::RootView;
use crate::ui::theme::apply_theme;
use crate::ui::widgets::{labeled_input, option_chip};

const ACTIVE_CHOICES: [i64; 9] = [1, 2, 3, 4, 5, 8, 10, 15, 20];
const CONNECTION_CHOICES: [i64; 8] = [1, 2, 4, 8, 12, 16, 24, 32];
const RETRY_CHOICES: [i64; 9] = [0, 1, 2, 3, 4, 5, 8, 10, 20];
const SPEED_CHOICES: [i64; 9] = [0, 512, 1024, 2048, 5120, 10240, 20480, 51200, 102400];

pub fn render(view: &mut RootView, cx: &mut Context<RootView>) -> impl IntoElement {
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(gpui::black().opacity(0.45))
        .child(
            v_flex()
                .w(px(640.0))
                .max_h(px(640.0))
                .p_5()
                .gap_3()
                .rounded_lg()
                .bg(cx.theme().background)
                .border_1()
                .border_color(cx.theme().border)
                .child(div().text_lg().font_semibold().child("设置"))
                .child(
                    h_flex()
                        .gap_2()
                        .child(section_chip(view, "downloads", "下载", cx))
                        .child(section_chip(view, "proxy", "代理", cx))
                        .child(section_chip(view, "appearance", "外观", cx)),
                )
                .child(match view.settings_section {
                    "proxy" => render_proxy(view, cx).into_any_element(),
                    "appearance" => render_appearance(view, cx).into_any_element(),
                    _ => render_downloads(view, cx).into_any_element(),
                })
                .child(
                    h_flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("settings-cancel")
                                .ghost()
                                .label("取消")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.settings_open = false;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("settings-save")
                                .primary()
                                .label("保存设置")
                                .on_click(cx.listener(|this, _, _, cx| save(this, cx))),
                        ),
                ),
        )
}

fn render_downloads(view: &RootView, cx: &mut Context<RootView>) -> impl IntoElement {
    v_flex()
        .gap_3()
        .child(
            h_flex()
                .gap_2()
                .items_end()
                .child(div().flex_1().child(labeled_input("默认下载目录", &view.settings_dir)))
                .child(
                    Button::new("browse-settings")
                        .ghost()
                        .label("浏览…")
                        .on_click(cx.listener(|this, _, window, cx| {
                            let current = crate::ui::root::value(&this.settings_dir, cx);
                            if let Some(path) = this.service.pick_directory(&current) {
                                crate::ui::root::set_value(&this.settings_dir, &path, window, cx);
                            }
                        })),
                ),
        )
        .child(choice_row("同时下载", &ACTIVE_CHOICES, view.settings_active, |this, n| {
            this.settings_active = n;
        }, cx))
        .child(choice_row(
            "默认连接",
            &CONNECTION_CHOICES,
            view.settings_connections,
            |this, n| this.settings_connections = n,
            cx,
        ))
        .child(choice_row("重试次数", &RETRY_CHOICES, view.settings_retry, |this, n| {
            this.settings_retry = n;
        }, cx))
        .child(choice_row("限速 KB/s", &SPEED_CHOICES, view.settings_speed_kb, |this, n| {
            this.settings_speed_kb = n;
        }, cx))
        .child(toggle("clipboard", "剪贴板监控", view.settings_clipboard, |this| {
            this.settings_clipboard = !this.settings_clipboard;
        }, cx))
        .child(toggle("tray", "关闭时最小化到托盘", view.settings_tray, |this| {
            this.settings_tray = !this.settings_tray;
        }, cx))
        .child(toggle("hls", "HLS 完成后转码", view.settings_hls, |this| {
            this.settings_hls = !this.settings_hls;
        }, cx))
}

fn render_proxy(view: &RootView, cx: &mut Context<RootView>) -> impl IntoElement {
    v_flex()
        .gap_3()
        .child(toggle("proxy-enabled", "启用代理", view.settings_proxy, |this| {
            this.settings_proxy = !this.settings_proxy;
        }, cx))
        .child(labeled_input("代理地址", &view.settings_proxy_url))
        .child(labeled_input("用户名", &view.settings_proxy_user))
        .child(labeled_input("密码", &view.settings_proxy_pass))
}

fn render_appearance(view: &RootView, cx: &mut Context<RootView>) -> impl IntoElement {
    h_flex()
        .gap_2()
        .child(option_chip("theme-dark", "深色", view.settings_theme == "dark").on_click(
            cx.listener(|this, _, _, cx| {
                this.settings_theme = "dark".into();
                cx.notify();
            }),
        ))
        .child(option_chip("theme-light", "浅色", view.settings_theme == "light").on_click(
            cx.listener(|this, _, _, cx| {
                this.settings_theme = "light".into();
                cx.notify();
            }),
        ))
}

fn save(view: &mut RootView, cx: &mut Context<RootView>) {
    match crate::forms::validate_settings_form(
        &crate::ui::root::value(&view.settings_dir, cx),
        view.settings_active,
        view.settings_connections,
        view.settings_retry,
        view.settings_speed_kb,
        view.settings_clipboard,
        view.settings_tray,
        view.settings_hls,
        &view.settings_theme,
        view.settings_proxy,
        &crate::ui::root::value(&view.settings_proxy_url, cx),
        &crate::ui::root::value(&view.settings_proxy_user, cx),
        &crate::ui::root::value(&view.settings_proxy_pass, cx),
    ) {
        Ok(settings) => match view.service.save_settings(settings) {
            Ok(saved) => {
                apply_theme(&saved.theme, cx);
                view.settings_open = false;
                view.error.clear();
            }
            Err(error) => view.error = error.to_string(),
        },
        Err(error) => view.error = error,
    }
    cx.notify();
}

fn section_chip(
    view: &RootView,
    id: &'static str,
    label: &'static str,
    cx: &mut Context<RootView>,
) -> impl IntoElement {
    option_chip(id, label, view.settings_section == id).on_click(cx.listener(move |this, _, _, cx| {
        this.settings_section = id;
        cx.notify();
    }))
}

fn choice_row(
    label: &'static str,
    choices: &'static [i64],
    current: i64,
    assign: fn(&mut RootView, i64),
    cx: &mut Context<RootView>,
) -> impl IntoElement {
    v_flex().gap_1().child(div().text_sm().child(label)).child(h_flex().gap_1().children(
        choices.iter().copied().map(move |n| {
            Button::new(SharedString::from(format!("{label}-{n}")))
                .label(n.to_string())
                .when(current == n, |this| this.primary())
                .when(current != n, |this| this.ghost())
                .on_click(cx.listener(move |this, _, _, cx| {
                    assign(this, n);
                    cx.notify();
                }))
        }),
    ))
}

fn toggle(
    id: &'static str,
    label: &'static str,
    on: bool,
    flip: fn(&mut RootView),
    cx: &mut Context<RootView>,
) -> impl IntoElement {
    option_chip(id, format!("{label}: {}", if on { "开" } else { "关" }), on).on_click(
        cx.listener(move |this, _, _, cx| {
            flip(this);
            cx.notify();
        }),
    )
}
