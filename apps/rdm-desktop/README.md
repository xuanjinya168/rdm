# RDM Desktop

基于 **Rust + GPUI**（`gpui-fast` + `gpui-kit`）的桌面壳，运行于 RDM 后端 crate
（`rdm-service` → `rdm-engine` / `rdm-http` / `rdm-storage` / `rdm-domain`）之上。

## 运行

需要 Rust stable（见仓库根目录 `rust-toolchain.toml`）。不再需要 Node 来启动桌面端。

```powershell
cargo run -p rdm-desktop
```

Release 可执行文件：

```powershell
cargo build --release -p rdm-desktop
.\target\release\rdm-desktop.exe
```

打包（exe + 旁路 ffmpeg）到 `target/release/bundle/portable`：

```powershell
pwsh tools/package.ps1
```

## 结构

```
apps/rdm-desktop/
├─ src/                GPUI 界面、Tokio 桥、系统集成、扩展桥
├─ binaries/ffmpeg.exe 随包装的 HLS 后处理工具（Git LFS）
└─ scripts/            拉取 ffmpeg 的辅助脚本
```

进度通过进程内事件总线刷新界面。浏览器扩展仍走 `127.0.0.1:43721`。
设置 `RDM_SMOKE_CONTROL=1` 时会额外在 `127.0.0.1:43722` 开放冒烟控制面。
