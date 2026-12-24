# MiniThemeSwitch · Rust 原生重写版（实验）

这是按 C# v1.0.2 源码逐项移植的 Rust 实验版，只使用 Win32 API（`windows-sys`、`winreg`、`chrono`），**运行时不依赖 .NET**。

## 已实现

- 托盘图标 + 右键菜单（立即切换、暂停、设置时间、强制刷新任务栏、关于、退出）
- 按两个时间点自动切换 `AppsUseLightTheme` / `SystemUsesLightTheme`
- 广播 `WM_SETTINGCHANGE` / `WM_THEMECHANGED`，逐个重绘 `Shell_TrayWnd` / `Shell_SecondaryTrayWnd`
- 跨午夜时间、两个时间相同则不切换、手动切换后到点恢复
- 设置窗口（原生 Win32 对话框 + 日期时间选择控件）
- 关于窗口（版本、仓库链接、配置/日志路径、打开文件夹/日志按钮）
- 嵌入原版 `app.ico` 与 1.0.2.0 版本信息（`app.rc`，由 `build.ps1` 调用 `windres` 编译）
- 开机自启：写 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`
- 单实例：与 C# 版共用 `Local\MiniThemeSwitch.SingleInstance` 和 `Local\MiniThemeSwitch.Show`，第二个实例会让第一个实例弹出设置
- 配置/日志格式和路径与 C# 版一致：`%APPDATA%\MiniThemeSwitch\settings.ini`、`app.log`
- 命令行模式：`--light`、`--dark`、`--fix`、`--auto`
- 响应休眠恢复、解锁、`TaskbarCreated`（explorer 重启后恢复托盘图标）

## 与 C# 版的差异

- 设置/关于窗口是原生 Win32 对话框，8pt 字号，尺寸和控件风格与 WinForms 版略有差别。
- 关于窗口版本文字为“1.0.2（Rust 原生重写版）”。
- 尚未经过长时间运行回归；C# 原版保留作回退。

两个版本共用配置和单实例名称，**不能同时常驻**。要切换到另一版，先退出当前版，再启动另一版即可。

## 本机当前状态（2026-12-24）

- 运行中的版本：`D:\Software\MiniThemeSwitch\MiniThemeSwitch-v1.0.2-rust.exe`
- 开机自启和两个快捷方式都已指向 Rust 版
- 原 .NET v1.0.2 仍在同目录的 `MiniThemeSwitch-v1.0.2.exe`，可随时回退
- 源码改动在本仓库的 `rust-rewrite` 分支

### 内存（同一台机器，空闲托盘状态）

| 指标 | .NET v1.0.2 | Rust v1.0.2（冷启动后） |
|---|---:|---:|
| 专用工作集（任务管理器“内存”口径） | 15.32 MB | 1.28 MB |
| 完整工作集（含共享页） | 57.43 MB | 12.16 MB |
| 私有提交 | 32.42 MB | 1.80 MB |
| 句柄 / 线程 | 375 / 5 | 159 / 5 |
| 10 秒空闲 CPU | 0 ms | 0 ms |

打开过设置/关于窗口后，Rust 版会加载 `comctl32` 等，工作集约为 19.9 MB、专用工作集约 1.8 MB；重新启动后回到上表水平。

## 构建

本机已安装 Rust 1.100.1（`x86_64-pc-windows-gnu`）和 MSYS2 binutils。构建入口：

```powershell
powershell -ExecutionPolicy Bypass -File .\build.ps1
```

脚本会使用 `%USERPROFILE%\.rust-tools\msys2-binutils` 里的 `as.exe`，生成 `dist\MiniThemeSwitch-v1.0.2-rust.exe`。

请用这个脚本构建；直接 `cargo build` 不会经过 `windres` 嵌入 `app.rc` 里的图标和版本信息。

`tools\dlltool_wrapper.rs` 是因为本机 Rust 自带的 GNU dlltool 在 rustc 传入 `--temp-prefix <dll>:` 时无法正常创建临时文件，同时默认找不到 `as.exe`。包装器只做两件事：去掉 `--temp-prefix` 参数，并向 dlltool 传入 `-S <as.exe>`。另外把构建输出目录设到较短的 `D:\mts-rust-target`，避免 Windows 260 字符路径限制。
