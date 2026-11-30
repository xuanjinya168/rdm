use gpui_kit::component::button::*;
use gpui_kit::component::input::Input;
use gpui_kit::component::ActiveTheme;
use gpui_kit::*;

use crate::format::{format_bytes, format_eta, format_speed, percent, status_label};
use crate::tasks::{can_delete_task, can_pause_task, can_start_task, TaskFilter};
use crate::ui::root::RootView;
use crate::ui::widgets::option_chip;

pub fn render(view: &mut RootView, cx: &mut Context<RootView>) -> impl IntoElement {
    let visible = view.visible_tasks();
    let can_start = visible.iter().any(|task| view.selected.contains(&task.id) && can_start_task(task));
    let can_pause = visible.iter().any(|task| view.selected.contains(&task.id) && can_pause_task(task));
    let can_delete = visible.iter().any(|task| view.selected.contains(&task.id) && can_delete_task(task));

    v_flex()
        .flex_1()
        .gap_3()
        .child(
            h_flex()
                .gap_2()
                .child(Input::new(&view.quick_url).h(px(34.0)))
                .child(
                    Button::new("quick-add")
                        .primary()
                        .label("添加")
                        .on_click(cx.listener(|this, _, window, cx| this.quick_add(window, cx))),
                )
                .child(
                    Button::new("new-download")
                        .ghost()
                        .label("新建下载")
                        .on_click(cx.listener(|this, _, window, cx| this.open_add("", "", "", window, cx))),
                ),
        )
        .when(!view.error.is_empty(), |this| {
            this.child(div().text_sm().text_color(cx.theme().danger).child(view.error.clone()))
        })
        .child(
            h_flex()
                .gap_2()
                .child(filter_chip(view, TaskFilter::All, cx))
                .child(filter_chip(view, TaskFilter::Active, cx))
                .child(filter_chip(view, TaskFilter::Completed, cx))
                .child(filter_chip(view, TaskFilter::Other, cx))
                .child(div().flex_1())
                .child(
                    Button::new("sel-start")
                        .ghost()
                        .label("开始")
                        .disabled(!can_start)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.run_selected(can_start_task, RootView::start_task, cx);
                        })),
                )
                .child(
                    Button::new("sel-pause")
                        .ghost()
                        .label("暂停")
                        .disabled(!can_pause)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.run_selected(can_pause_task, RootView::pause_task, cx);
                        })),
                )
                .child(
                    Button::new("sel-delete")
                        .ghost()
                        .label("删除")
                        .disabled(!can_delete)
                        .on_click(cx.listener(|this, _, _, cx| {
                            let targets = this
                                .tasks
                                .iter()
                                .filter(|task| this.selected.contains(&task.id))
                                .cloned()
                                .collect();
                            this.request_delete(targets, cx);
                        })),
                ),
        )
        .child(
            v_flex()
                .flex_1()
                .gap_1()
                .children(visible.into_iter().map(|task| {
                    let id = task.id.clone();
                    let selected = view.selected.contains(&id);
                    let focused = view.focused.as_deref() == Some(id.as_str());
                    let speed = view.speeds.get(&id).copied().unwrap_or(0.0);
                    let title = if task.filename.is_empty() {
                        task.url.clone()
                    } else {
                        task.filename.clone()
                    };
                    let progress = format!(
                        "{} / {} · {} · {}",
                        format_bytes(task.downloaded),
                        task.total_size.map(format_bytes).unwrap_or_else(|| "未知".into()),
                        format_speed(speed),
                        format_eta(task, speed)
                    );
                    let can_reveal = task.output_path().is_file() || std::path::Path::new(&task.destination).exists();
                    h_flex()
                        .w_full()
                        .p_2()
                        .gap_3()
                        .rounded_md()
                        .border_1()
                        .border_color(if focused {
                            cx.theme().accent
                        } else {
                            cx.theme().border
                        })
                        .when(selected, |this| this.bg(cx.theme().accent.opacity(0.12)))
                        .on_click(cx.listener({
                            let id = id.clone();
                            move |this, _, _, cx| {
                                if this.selected.contains(&id) {
                                    this.selected.remove(&id);
                                } else {
                                    this.selected.insert(id.clone());
                                }
                                this.focused = Some(id.clone());
                                cx.notify();
                            }
                        }))
                        .child(
                            v_flex()
                                .flex_1()
                                .gap_1()
                                .child(h_flex().justify_between().child(div().font_semibold().child(title)).child(
                                    div().text_sm().child(status_label(task.status)),
                                ))
                                .child(div().text_xs().child(task.url.clone()))
                                .child(
                                    div()
                                        .w_full()
                                        .h(px(6.0))
                                        .rounded_full()
                                        .bg(cx.theme().border)
                                        .child(
                                            div()
                                                .h_full()
                                                .w(relative(percent(task) as f32 / 100.0))
                                                .rounded_full()
                                                .bg(cx.theme().accent),
                                        ),
                                )
                                .child(div().text_xs().child(progress)),
                        )
                        .child(
                            v_flex()
                                .gap_1()
                                .child(
                                    Button::new(SharedString::from(format!("start-{}", id)))
                                        .ghost()
                                        .label("开始")
                                        .disabled(!can_start_task(task))
                                        .on_click(cx.listener({
                                            let id = id.clone();
                                            move |this, _, _, _| this.start_task(&id)
                                        })),
                                )
                                .child(
                                    Button::new(SharedString::from(format!("pause-{}", id)))
                                        .ghost()
                                        .label("暂停")
                                        .disabled(!can_pause_task(task))
                                        .on_click(cx.listener({
                                            let id = id.clone();
                                            move |this, _, _, _| this.pause_task(&id)
                                        })),
                                )
                                .child(
                                    Button::new(SharedString::from(format!("cancel-{}", id)))
                                        .ghost()
                                        .label("取消")
                                        .on_click(cx.listener({
                                            let id = id.clone();
                                            move |this, _, _, _| this.cancel_task(&id)
                                        })),
                                )
                                .child(
                                    Button::new(SharedString::from(format!("reveal-{}", id)))
                                        .ghost()
                                        .label("定位文件")
                                        .disabled(!can_reveal)
                                        .on_click(cx.listener({
                                            let id = id.clone();
                                            move |this, _, _, cx| {
                                                if let Err(error) = this.service.reveal_task(&id) {
                                                    this.error = error.to_string();
                                                    cx.notify();
                                                }
                                            }
                                        })),
                                )
                                .child(
                                    Button::new(SharedString::from(format!("delete-{}", id)))
                                        .ghost()
                                        .label("删除")
                                        .on_click(cx.listener({
                                            let task = task.clone();
                                            move |this, _, _, cx| this.request_delete(vec![task.clone()], cx)
                                        })),
                                ),
                        )
                })),
        )
}

fn filter_chip(
    view: &RootView,
    filter: TaskFilter,
    cx: &mut Context<RootView>,
) -> impl IntoElement {
    let label = match filter {
        TaskFilter::All => "全部",
        TaskFilter::Active => "进行中",
        TaskFilter::Completed => "已完成",
        TaskFilter::Other => "其他",
    };
    option_chip(
        SharedString::from(format!("filter-{}", filter.as_str())),
        label,
        view.filter == filter,
    )
    .on_click(cx.listener(move |this, _, _, cx| {
        this.filter = filter;
        cx.notify();
    }))
}
