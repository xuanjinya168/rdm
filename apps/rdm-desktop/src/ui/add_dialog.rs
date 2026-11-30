use gpui_kit::component::button::*;
use gpui_kit::component::ActiveTheme;
use gpui_kit::*;

use crate::ui::root::RootView;
use crate::ui::widgets::labeled_input;

const CONNECTION_CHOICES: [u32; 8] = [1, 2, 4, 8, 12, 16, 24, 32];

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
                .w(px(520.0))
                .p_5()
                .gap_3()
                .rounded_lg()
                .bg(cx.theme().background)
                .border_1()
                .border_color(cx.theme().border)
                .child(div().text_lg().font_semibold().child("新建下载"))
                .child(div().text_sm().child("添加下载地址并选择文件保存位置。"))
                .child(labeled_input("下载地址", &view.add_url))
                .child(
                    h_flex()
                        .gap_2()
                        .items_end()
                        .child(div().flex_1().child(labeled_input("保存位置", &view.add_dest)))
                        .child(
                            Button::new("browse-add")
                                .ghost()
                                .label("浏览…")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    let current = crate::ui::root::value(&this.add_dest, cx);
                                    if let Some(path) = this.service.pick_directory(&current) {
                                        crate::ui::root::set_value(&this.add_dest, &path, window, cx);
                                    }
                                })),
                        ),
                )
                .child(labeled_input("文件名称", &view.add_filename))
                .child(
                    v_flex().gap_1().child(div().text_sm().child("并发连接")).child(
                        h_flex().gap_1().children(CONNECTION_CHOICES.into_iter().map(|n| {
                            let active = view.add_connections == n;
                            Button::new(SharedString::from(format!("conn-{n}")))
                                .label(n.to_string())
                                .when(active, |this| this.primary())
                                .when(!active, |this| this.ghost())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.add_connections = n;
                                    cx.notify();
                                }))
                        })),
                    ),
                )
                .child(labeled_input("SHA-256", &view.add_sha256))
                .child(
                    h_flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("add-cancel")
                                .ghost()
                                .label("取消")
                                .on_click(cx.listener(|this, _, _, cx| this.close_add(cx))),
                        )
                        .child(
                            Button::new("add-submit")
                                .primary()
                                .label("开始下载")
                                .on_click(cx.listener(|this, _, window, cx| this.submit_add(window, cx))),
                        ),
                ),
        )
}
