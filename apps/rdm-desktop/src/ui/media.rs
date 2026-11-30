use gpui_kit::component::button::*;
use gpui_kit::component::input::Input;
use gpui_kit::component::ActiveTheme;
use gpui_kit::*;

use crate::ui::root::RootView;

pub fn render(view: &mut RootView, _window: &mut Window, cx: &mut Context<RootView>) -> impl IntoElement {
    v_flex()
        .flex_1()
        .gap_3()
        .child(div().text_sm().child("解析 X / Instagram / Threads 帖子中的媒体。"))
        .child(
            h_flex()
                .gap_2()
                .child(Input::new(&view.media_url))
                .child(
                    Button::new("resolve-media")
                        .primary()
                        .label(if view.media_busy { "解析中…" } else { "解析" })
                        .disabled(view.media_busy)
                        .on_click(cx.listener(|this, _, _, cx| start_resolve(this, cx))),
                ),
        )
        .when(!view.media_message.is_empty(), |this| {
            this.child(div().text_sm().child(view.media_message.clone()))
        })
        .children(view.media_result.iter().flat_map(|post| {
            post.media.iter().enumerate().map(|(index, item)| {
                let filename = item.filename.clone();
                let url = item.url.clone();
                h_flex()
                    .w_full()
                    .p_2()
                    .gap_3()
                    .border_1()
                    .border_color(cx.theme().border)
                    .rounded_md()
                    .child(
                        v_flex()
                            .flex_1()
                            .child(div().font_semibold().child(filename.clone()))
                            .child(div().text_xs().child(format!(
                                "{} · {}×{}",
                                item.ext, item.width, item.height
                            ))),
                    )
                    .child(
                        Button::new(SharedString::from(format!("media-dl-{index}")))
                            .primary()
                            .label("加入下载")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                match this.service.add_download(
                                    &url,
                                    None,
                                    None,
                                    &filename,
                                    "",
                                    "",
                                ) {
                                    Ok(task) => {
                                        this.apply_public_update(task, cx);
                                        this.media_message = "已加入下载队列。".into();
                                    }
                                    Err(error) => this.media_message = error.to_string(),
                                }
                                cx.notify();
                            })),
                    )
            })
        }))
}

fn start_resolve(view: &mut RootView, cx: &mut Context<RootView>) {
    let url = crate::ui::root::value(&view.media_url, cx);
    if !rdm_domain::validation::is_http_url(&url) {
        view.media_message = "请输入有效的网页或媒体地址。".into();
        cx.notify();
        return;
    }
    view.media_busy = true;
    view.media_message = "正在解析链接…".into();
    view.media_result = None;
    let service = view.service.clone();
    cx.spawn(async move |this, mut cx| {
        let result = service.runtime.spawn(async move { service.resolve_media(&url).await }).await;
        this.update(&mut cx, |this, cx| {
            this.media_busy = false;
            match result {
                Ok(Ok(post)) => {
                    this.media_message = format!("解析成功，找到 {} 个媒体文件。", post.media.len());
                    this.media_result = Some(post);
                }
                Ok(Err(error)) => this.media_message = error.to_string(),
                Err(error) => this.media_message = error.to_string(),
            }
            cx.notify();
        })
        .ok();
    })
    .detach();
    cx.notify();
}

impl RootView {
    pub fn apply_public_update(&mut self, task: rdm_domain::DownloadTask, cx: &mut Context<Self>) {
        self.apply_visible_task(task, cx);
    }

    fn apply_visible_task(&mut self, task: rdm_domain::DownloadTask, cx: &mut Context<Self>) {
        if let Some(existing) = self.tasks.iter_mut().find(|item| item.id == task.id) {
            *existing = task;
        } else {
            self.tasks.push(task);
        }
        cx.notify();
    }
}
