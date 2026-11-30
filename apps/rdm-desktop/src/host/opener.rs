use std::path::Path;
use std::process::Command;

use anyhow::Context;
use rdm_service::DownloadManager;

pub fn reveal_task(manager: &DownloadManager, id: &str) -> anyhow::Result<()> {
    let task = manager
        .get_task(id)
        .ok_or_else(|| anyhow::anyhow!("下载任务不存在。"))?;
    let output = task.output_path();
    if output.is_file() {
        reveal_file(&output)
    } else {
        let directory = Path::new(&task.destination);
        std::fs::create_dir_all(directory).context("create destination")?;
        open_path(directory)
    }
}

fn reveal_file(path: &Path) -> anyhow::Result<()> {
    #[cfg(windows)]
    {
        let status = Command::new("explorer")
            .arg(format!("/select,{}", path.to_string_lossy()))
            .status()
            .context("open explorer")?;
        if !status.success() {
            anyhow::bail!("explorer exited with {status}");
        }
        return Ok(());
    }
    #[cfg(not(windows))]
    {
        if let Some(parent) = path.parent() {
            return open_path(parent);
        }
        open_path(path)
    }
}

fn open_path(path: &Path) -> anyhow::Result<()> {
    opener::open(path).map_err(|error| anyhow::anyhow!(error.to_string()))
}
