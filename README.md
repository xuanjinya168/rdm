# RDM (Rust Download Manager)

RDM（Rust Download Manager）是一个 Windows HTTP/HTTPS 多连接分段下载管理器，使用 **Rust** 编写。
桌面界面是原生无边框窗口，基于 **eframe 0.31（egui）**。

## 下载与安装

前往 [Releases](https://github.com/xuanjinya168/rdm/releases/latest) 下载对应产物：

| 产物 | 适用场景 |
|---|---|
| `rdm-vX.Y.Z-windows-x64-setup.exe` | **推荐**。用户级安装到 `%LOCALAPPDATA%\Programs\RDM`，无需管理员权限，自动创建桌面 / 开始菜单快捷方式与卸载项，支持软件内一键静默升级 |
| `rdm-vX.Y.Z-windows-x64-portable.zip` | 解压即用的便携版，直接运行 `rdm-desktop.exe`。便携版也可以检查更新，但升级会安装到本机程序目录 |
| `SHA256SUMS.txt` | 两个产物的 SHA-256，可用 `Get-FileHash .\<文件> -Algorithm SHA256` 核对 |

需要 Windows 10 及以上（x64）。Windows 11 自动启用原生 DWM 圆角，Windows 10 回退到区域圆角。
配置与任务数据库存放在 `%LOCALAPPDATA%\RDM`，
安装版与便携版共用同一份数据，可以在两者之间直接切换。

HLS 自动封装为 MP4 需要 `ffmpeg`：放在 `rdm-desktop.exe` 同目录，或加入系统 `PATH`。
设置页会实时显示本机 `ffmpeg` 与 GPU 编码器是否就绪。

## 功能

- HTTP/HTTPS 多连接分段下载,动态分段窃取
- 暂停、继续、取消和失败重试
- SQLite 任务持久化,程序重启后断点续传
- 可选 SHA-256 完整性校验
- 下载队列、并发任务数量与全局限速
- 不支持 Range 的服务器自动降级为单连接
- 剪贴板 URL 识别、系统托盘、下载完成通知、单实例 URL 接管
- 软件内检查更新与静默升级（自动校验 `SHA256SUMS.txt` 并复用内置代理），提供 Windows 安装版与便携版双产物
- `.part` 临时文件、文件大小校验及原子重命名
- 可注册下载 Provider,为认证 / 签名链接预留扩展点
- X / Twitter、Instagram、Threads 帖子媒体解析
- 浏览器扩展（MV3）：支持下载拦截、媒体嗅探（图片/视频/音频/m3u8），右键菜单，
  详见 [`apps/rdm-extension/README.md`](apps/rdm-extension/README.md)

## 项目结构

```
├─ crates/
│  ├─ rdm-domain     领域模型、校验、分段规划、配置(纯逻辑)
│  ├─ rdm-storage    SQLite 持久化 + 迁移
│  ├─ rdm-http       reqwest 客户端、URL 探测、Provider
│  ├─ rdm-engine     分段下载引擎(tokio):动态分段、续传、限速、SHA-256
│  ├─ rdm-service    下载队列 / 调度器(DownloadManager)
│  ├─ rdm-resolver   X / Twitter、Instagram、Threads 媒体解析
│  └─ rdm-bridge     浏览器扩展使用的本地 HTTP 桥
└─ apps/
   ├─ rdm-desktop    eframe / egui 原生桌面窗口（独立 workspace，直接调用下载引擎）
   └─ rdm-extension  浏览器扩展(MV3):拦截下载交给桌面端
```

依赖方向：`domain ← storage ← http ← engine ← service ← rdm-desktop`，
`rdm-bridge` 只依赖 `rdm-domain`。桌面进程在界面线程之外启动 tokio，
再把进度和桥命令通过事件队列送进 eframe 主循环。

## 构建与测试

### 后端(Rust workspace)

需要 Rust stable(见 `rust-toolchain.toml`)。

```powershell
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

### 桌面应用

需要 Rust stable。桌面 crate 不在根 workspace 里，避免后端测试编译 GUI 依赖。

```powershell
cd apps/rdm-desktop
cargo test
cargo build --release   # target/release/rdm-desktop.exe
```

详见 [`apps/rdm-desktop/README.md`](apps/rdm-desktop/README.md)。

发布前还需按 [`SMOKE_TEST.md`](SMOKE_TEST.md) 在真实 Windows 桌面完成运行期验收。

### 浏览器扩展

需要 Node ≥ 18。扩展无打包步骤，以源码加载。

```powershell
cd apps/rdm-extension
npm test            # 运行纯逻辑单测（node --test）
npm run icons       # 重新生成占位图标（可选）
```

在 Chrome/Edge 中通过「加载已解压的扩展程序」选择 `apps/rdm-extension/`
目录即可安装，详见 [`apps/rdm-extension/README.md`](apps/rdm-extension/README.md)。

## 数据目录

配置、SQLite 数据库默认保存在 `%LOCALAPPDATA%\RDM`,迁移通过 SQLite
`PRAGMA user_version` 管理。

当前版本不含 BT、FTP 或 DRM 下载。浏览器扩展通过仅监听 127.0.0.1 的
本地 HTTP 桥与桌面端协作。

## 许可证

[MIT](LICENSE)
