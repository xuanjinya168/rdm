use rdm_domain::{DownloadTask, TaskStatus};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskFilter {
    All,
    Active,
    Completed,
    Other,
}

impl TaskFilter {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Active => "active",
            Self::Completed => "completed",
            Self::Other => "other",
        }
    }
}

pub fn is_active_status(status: TaskStatus) -> bool {
    matches!(
        status,
        TaskStatus::Queued | TaskStatus::Probing | TaskStatus::Downloading | TaskStatus::Verifying
    )
}

pub fn is_pausable_status(status: TaskStatus) -> bool {
    matches!(
        status,
        TaskStatus::Probing | TaskStatus::Downloading | TaskStatus::Verifying
    )
}

pub fn matches_task_filter(task: &DownloadTask, filter: TaskFilter) -> bool {
    match filter {
        TaskFilter::All => true,
        TaskFilter::Active => is_active_status(task.status),
        TaskFilter::Completed => task.status == TaskStatus::Completed,
        TaskFilter::Other => matches!(
            task.status,
            TaskStatus::Paused | TaskStatus::Failed | TaskStatus::Canceled
        ),
    }
}

pub fn can_start_task(task: &DownloadTask) -> bool {
    !is_active_status(task.status) && task.status != TaskStatus::Completed
}

pub fn can_pause_task(task: &DownloadTask) -> bool {
    is_pausable_status(task.status)
}

pub fn can_delete_task(task: &DownloadTask) -> bool {
    !is_active_status(task.status)
}

pub fn merge_task_snapshots(
    initial: impl IntoIterator<Item = DownloadTask>,
    updates: impl IntoIterator<Item = DownloadTask>,
) -> Vec<DownloadTask> {
    use std::collections::BTreeMap;
    let mut merged: BTreeMap<String, DownloadTask> = initial
        .into_iter()
        .map(|task| (task.id.clone(), task))
        .collect();
    for task in updates {
        match merged.get(&task.id) {
            Some(previous) if task.updated_at < previous.updated_at => {}
            _ => {
                merged.insert(task.id.clone(), task);
            }
        }
    }
    merged.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn task(id: &str, status: TaskStatus, updated_at: f64) -> DownloadTask {
        let mut task = DownloadTask::create("https://x/y", Path::new("C:/dl"), 4, "f.bin", "").unwrap();
        task.id = id.into();
        task.status = status;
        task.updated_at = updated_at;
        task
    }

    #[test]
    fn buffered_updates_replace_older_initial_snapshots() {
        let merged = merge_task_snapshots(
            [task("a", TaskStatus::Downloading, 10.0)],
            [task("a", TaskStatus::Completed, 12.0)],
        );
        assert_eq!(merged[0].status, TaskStatus::Completed);
    }

    #[test]
    fn older_updates_cannot_overwrite_newer_snapshots() {
        let merged = merge_task_snapshots(
            [task("a", TaskStatus::Completed, 12.0)],
            [
                task("a", TaskStatus::Downloading, 10.0),
                task("b", TaskStatus::Queued, 11.0),
            ],
        );
        assert_eq!(merged.len(), 2);
        let a = merged.iter().find(|task| task.id == "a").unwrap();
        assert_eq!(a.status, TaskStatus::Completed);
    }

    #[test]
    fn filters_classify_states() {
        let downloading = task("a", TaskStatus::Downloading, 1.0);
        let completed = task("b", TaskStatus::Completed, 1.0);
        let paused = task("c", TaskStatus::Paused, 1.0);
        let queued = task("d", TaskStatus::Queued, 1.0);
        assert!(matches_task_filter(&downloading, TaskFilter::Active));
        assert!(matches_task_filter(&completed, TaskFilter::Completed));
        assert!(matches_task_filter(&paused, TaskFilter::Other));
        assert!(!matches_task_filter(&queued, TaskFilter::Other));
    }

    #[test]
    fn actions_follow_lifecycle() {
        let paused = task("a", TaskStatus::Paused, 1.0);
        let completed = task("b", TaskStatus::Completed, 1.0);
        let downloading = task("c", TaskStatus::Downloading, 1.0);
        let failed = task("d", TaskStatus::Failed, 1.0);
        let queued = task("e", TaskStatus::Queued, 1.0);
        assert!(can_start_task(&paused));
        assert!(!can_start_task(&completed));
        assert!(can_pause_task(&downloading));
        assert!(!can_pause_task(&queued));
        assert!(can_delete_task(&failed));
        assert!(!can_delete_task(&downloading));
    }
}
