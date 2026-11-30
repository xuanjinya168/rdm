use rdm_domain::{DownloadTask, TaskStatus};

const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];

pub fn format_bytes(value: u64) -> String {
    if value == 0 {
        return "0 B".into();
    }
    let mut size = value as f64;
    let mut unit = 0;
    while size >= 1024.0 && unit < UNITS.len() - 1 {
        size /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{} {}", size as u64, UNITS[unit])
    } else {
        format!("{size:.1} {}", UNITS[unit])
    }
}

pub fn format_speed(value: f64) -> String {
    if value <= 0.0 {
        "—".into()
    } else {
        format!("{}/s", format_bytes(value as u64))
    }
}

pub fn format_eta(task: &DownloadTask, speed: f64) -> String {
    let Some(total) = task.total_size else {
        return "—".into();
    };
    if speed <= 0.0 {
        return "—".into();
    }
    let remaining = total.saturating_sub(task.downloaded);
    if remaining == 0 {
        return "—".into();
    }
    let seconds = (remaining as f64 / speed).round() as u64;
    if seconds < 60 {
        format!("{seconds} 秒")
    } else if seconds < 3600 {
        let m = seconds / 60;
        let s = seconds % 60;
        if s == 0 {
            format!("{m} 分")
        } else {
            format!("{m} 分 {s} 秒")
        }
    } else {
        let h = seconds / 3600;
        let m = (seconds % 3600) / 60;
        if m == 0 {
            format!("{h} 时")
        } else {
            format!("{h} 时 {m} 分")
        }
    }
}

pub fn percent(task: &DownloadTask) -> f64 {
    task.progress() * 100.0
}

pub fn status_label(status: TaskStatus) -> &'static str {
    match status {
        TaskStatus::Queued => "等待中",
        TaskStatus::Probing => "分析中",
        TaskStatus::Downloading => "下载中",
        TaskStatus::Verifying => "校验中",
        TaskStatus::Paused => "已暂停",
        TaskStatus::Completed => "已完成",
        TaskStatus::Failed => "失败",
        TaskStatus::Canceled => "已取消",
    }
}
