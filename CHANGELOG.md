# Changelog

本项目的重要变更记录在此文件中。

## 0.3.1（2026-11-30）

### 新增

- **Windows 安装版（Inno Setup）+ 便携版双产物发布**：新增 `packaging/windows/installer.iss` 与 `scripts/package-windows.ps1`，GitHub Release 同步产出 `rdm-vX.Y.Z-windows-x64-setup.exe`（默认免管理员用户级安装到 `%LOCALAPPDATA%\Programs\RDM`，自动创建桌面/开始菜单快捷方式与控制面板卸载项）及 `rdm-vX.Y.Z-windows-x64-portable.zip` + `SHA256SUMS.txt`。
- **软件内检查更新与一键静默升级**：新增 `updater` 模块，支持启动后静默检查与「偏好设置 → 外观与更新」（或点击侧边栏底部版本号）手动检查更新，复用已配置代理，下载安装包前按 `SHA256SUMS.txt` 校验完整性，一键静默覆盖升级并自动重启新版本。

## 0.3.0（2026-11-30）

### 重大变更

- 桌面界面从 Tauri 2 + Svelte 5 / GPUI 迁移为原生 Rust 无边框窗口，基于 **eframe 0.31（egui / glow）** 与暖米白（Warm Studio Linen）/ 暖炭黑（Studio Obsidian）双主题。窗口直接调用 `DownloadManager`、媒体解析器和本地 HTTP 桥，不再经过 WebView 或 Tauri 命令。
- Windows 可执行文件嵌入全新统一的暖陶土橙多分辨率品牌图标资源并启用 `windows_subsystem = "windows"`，支持 Windows 11 原生 DWM 圆角与系统托盘隐藏/恢复；浏览器扩展图标与仓库源 SVG 同步统一。
- 浏览器桥抽到 `crates/rdm-bridge`，保持 `127.0.0.1:43721` 上的 `GET /health`、`POST /downloads`、`POST /media-candidates`，并增加 `POST /activate` 供单实例接管激活已有窗口。
- 发布产物改为单个可执行文件（`rdm-desktop.exe` + `SHA256SUMS.txt`），不再生成 MSI / NSIS 安装包；HLS 转码优先使用可执行文件同目录的 `ffmpeg`，否则回退到 `PATH`。

### 交互与视觉体验改进

- **排版与语义色彩**：接入西文 `Segoe UI` + 中文 `Noto Sans SC`（回退 `Microsoft YaHei UI`）+ 独立中粗字族 + 等宽 `Cascadia Mono`；建立 1 对 1 语义色分工（陶土橙专用于品牌/主操作/重试，石板蓝专用于下载进行中与聚焦指示）。
- **下载中心**：快速添加支持按 Enter 一步直下；剪贴板监控改为顶部礼貌建议条（不覆盖输入）；新增任务搜索、清理已完成记录、未知总大小（HLS / 分块流）的不确定进度条与已下字节展示、排队中直接暂停、行内就近操作按钮（暂停/重试/继续/目录）、任务详情弹窗与复制完整错误/链接；修复表头与任务行精确列宽对齐。
- **媒体解析与扩展协作**：媒体解析页与浏览器嗅探弹窗均支持本次自定义保存目录，解析失败可一键直达网络代理设置；弹窗打开期间收到的新扩展请求自动排入顶栏「待确认」队列，避免覆盖编辑态。
- **偏好设置与停机反馈**：自绘 Studio 圆角边框输入框与下拉选择器；下载与外观设置即改即存，网络代理采用独立草稿与显式应用；`rdm-service` 暴露 `MediaToolsStatus` 在设置页实时显示本机 `ffmpeg` 与 GPU 编码器就绪状态；删除弹窗列出具体文件名，退出停机时显示明确进度遮罩。

## 0.2.2（2026-06-25）

### 新增

- 浏览器扩展（实验性）：MV3 扩展拦截浏览器下载或通过右键菜单把链接交给 RDM，自动跳过网页/小文件资源。拦截后桌面端会弹出与「新建下载」相同的确认框（文件名/保存位置/连接数），用户确认后才开始下载，体验对齐 IDM。
- 桌面端本地 HTTP 桥：Tauri setup hook 中起仅监听 127.0.0.1:43721 的 axum 服务，暴露 `GET /health` 与 `POST /downloads`（返回 202 Accepted），通过 `rdm://external-download` 事件把请求交给前端确认框，作为浏览器扩展与桌面端之间的协作通道。

## 0.2.1（2026-06-25）

### 改进

- 完成桌面界面与项目文档的中文本地化补齐。
- Release 校验和仅匹配当前 tag 版本的安装包，避免历史本地产物混入。

### 修复

- 自动化 release EXE 验收在重启后等待设置加载完成，避免主题持久化断言误报。
- 应用 Rust 格式化，确保发布前 `cargo fmt --check` 通过。

## 0.2.0（2026-06-18）

### 新增

- 支持解析 X / Twitter、Instagram 和 Threads 帖子中的图片与视频。
- 下载和媒体解析支持 HTTP、HTTPS、SOCKS5 代理及可选认证。
- 增加亮色、暗色主题和语义化颜色系统。
- 增加 Windows 发布前冒烟测试清单及本地 Range/慢速下载测试服务器。
- 增加直接驱动 release EXE 的 20 项自动化验收，以及 MSI/NSIS 安装包验收，并接入 Windows CI 与 Release。
- Release 自动生成并上传 MSI、NSIS 安装包的 `SHA256SUMS.txt`。

### 改进

- 强化分段响应校验、文件发布、SHA-256 校验和桌面退出流程。
- SHA-256 计算移至阻塞线程池，避免阻塞异步下载任务。
- 前端关键逻辑测试由 2 个扩展到 10 个，覆盖下载表单、设置、代理和任务操作。
- 更新正式应用图标，改善亮色主题对比度和任务界面状态表达。

### 修复

- 活动下载任务不再能通过右键菜单绕过删除限制。
- 修复首次通过 URL 参数启动时，前端尚未监听事件而丢失 URL 的竞态。
- 移除尚未实现的浏览器扩展和网页嗅探入口，避免展示不可用功能。

## 0.1.0（2026-06-13）

- 首个 Rust + Tauri 2 + Svelte 5 重写版本。
- 支持 HTTP/HTTPS 多连接下载、暂停续传、队列、限速、持久化和 SHA-256 校验。
