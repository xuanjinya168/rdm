# Contributing

RDM 是一个 Rust workspace，桌面应用在 `apps/rdm-desktop/`，基于 GPUI。

## 环境

- Rust stable（见 `rust-toolchain.toml`）
- Node ≥ 18 仅用于浏览器扩展与冒烟脚本

## 提交前必跑

后端:

```powershell
cargo fmt --check
cargo clippy --workspace --exclude rdm-desktop --all-targets -- -D warnings
cargo test --workspace --exclude rdm-desktop
```

桌面端:

```powershell
cargo clippy -p rdm-desktop --all-targets -- -D warnings
cargo test -p rdm-desktop
```

准备发布时还需执行根目录的 [`SMOKE_TEST.md`](SMOKE_TEST.md)。

## 设计约束

- 各 crate 单向依赖:`domain ← storage ← http ← engine ← service ← rdm-desktop`。
- UI 只消费来自 `DownloadManager` 的不可变任务快照。
- 共享可变状态只在持有对应锁时访问;`std::sync::Mutex` 的 guard 绝不跨 `.await`。
- 下载 worker 在报告终态前先持久化分段进度。
- 文件发布(publish)绝不覆盖已存在的输出文件。
- 数据库变更需要有序迁移加一条 schema 版本测试,并保持与现有库兼容。
- 注释解释并发 / 持久化 / 协议不变量,而非复述语句。
- 不要把全部界面状态塞进一个巨型 View；对话框和页面拆开渲染。
- `DownloadManager` / `resolve_media` 必须在 Tokio 运行时上执行。

源文件使用 UTF-8、LF、四空格缩进。
