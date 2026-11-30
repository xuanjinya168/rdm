use gpui_kit::component::button::*;
use gpui_kit::component::ActiveTheme;
use gpui_kit::*;

use crate::ui::root::RootView;

pub fn render(view: &mut RootView, cx: &mut Context<RootView>) -> impl IntoElement {
    let Some(media) = view.sniffed.clone() else {
        return div().into_any_element();
    };
    let title = media
        .page_title
        .clone()
        .unwrap_or_else(|| "嗅探到的媒体".into());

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
                .max_h(px(560.0))
                .p_5()
                .gap_3()
                .rounded_lg()
                .bg(cx.theme().background)
                .border_1()
                .border_color(cx.theme().border)
                .child(div().text_lg().font_semibold().child(title))
                .child(
                    v_flex().gap_2().children(media.candidates.iter().enumerate().map(|(index, item)| {
                        let filename = item
                            .filename
                            .clone()
                            .unwrap_or_else(|| item.url.clone());
                        let url = item.url.clone();
                        let referrer = item
                            .page_url
                            .clone()
                            .or_else(|| media.page_url.clone())
                            .unwrap_or_default();
                        h_flex()
                            .justify_between()
                            .gap_2()
                            .child(div().flex_1().child(filename.clone()))
                            .child(
                                Button::new(SharedString::from(format!("sniff-{index}")))
                                    .primary()
                                    .label("下载")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        match this.service.add_download(
                                            &url,
                                            None,
                                            None,
                                            &filename,
                                            "",
                                            &referrer,
                                        ) {
                                            Ok(task) => this.apply_public_update(task, cx),
                                            Err(error) => this.error = error.to_string(),
                                        }
                                        cx.notify();
                                    })),
                            )
                    })),
                )
                .child(
                    h_flex().justify_end().child(
                        Button::new("sniff-close")
                            .ghost()
                            .label("关闭")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.sniffed = None;
                                cx.notify();
                            })),
                    ),
                ),
        )
        .into_any_element()
}
