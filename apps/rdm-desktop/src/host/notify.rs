use rdm_domain::{DownloadTask, TaskStatus};

pub fn task_status_changed(previous: Option<TaskStatus>, task: &DownloadTask) {
    if previous == Some(task.status) {
        return;
    }
    match task.status {
        TaskStatus::Completed => send("下载完成", &display_name(task)),
        TaskStatus::Failed => send("下载失败", &display_name(task)),
        _ => {}
    }
}

fn display_name(task: &DownloadTask) -> String {
    if task.filename.is_empty() {
        task.url.clone()
    } else {
        task.filename.clone()
    }
}

fn send(title: &str, body: &str) {
    if let Err(error) = notify_rust::Notification::new()
        .appname("RDM")
        .summary(title)
        .body(body)
        .show()
    {
        tracing::warn!("Failed to send notification: {error}");
    }
}
