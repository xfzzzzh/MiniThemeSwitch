# MiniThemeSwitch

[![release](https://img.shields.io/github/v/release/xfzzzzh/MiniThemeSwitch)](https://github.com/xfzzzzh/MiniThemeSwitch/releases/latest)

Windows 浅色/深色自动切换小工具：常驻托盘，按两个时间点切换系统主题。

**v2.0 是 Rust 原生 Win32 重写版**：直接调用 Windows API，不再依赖 .NET Framework。

![设置界面](screenshot.png)

## v2.0 更新

- 用 Rust 完整重写，移除对 .NET Framework 4.8 的依赖
- 保留托盘菜单、定时切换、手动切换、自动切换开关、开机自启开关、设置时间、单实例等全部功能
- 新增关于窗口：版本、仓库地址、配置/日志路径，可一键打开
- exe 内嵌应用图标和版本信息
- 同样空闲状态下，专用工作集约从 15.3 MB 降到 1.3 MB

### v2.0.2

- 托盘菜单改为「开启自动切换」「开机自动启动」两个勾选项，去掉设置窗口里重复的开机启动项
- 设置窗口和托盘菜单顶部显示下次切换时间，修改时间时实时预览
- 「修复任务栏颜色」改名「强制刷新」；关于窗口去掉“Rust 原生重写版”字样
- 移除退出确认弹窗；取消开机自启动时现在会正确删除注册表启动项
- 发布者信息更新为 xfzzzzh

### v2.0.1

- 收紧设置窗口和关于窗口的字体、行距与窗口尺寸

> v1.0.2 的 C# 版源码仍在 git 历史及 `v1.0.2` 标签中，可供对照。

## 下载

**[⬇ 下载最新版](https://github.com/xfzzzzh/MiniThemeSwitch/releases/latest)** —— 单个 exe，免安装，不需要 .NET SDK 或任何运行时。

## 用法

1. 把 release 里的 exe 放到一个固定目录，双击运行。
2. 首次运行会弹出设置窗口，之后只驻留系统托盘（不弹窗）。
3. **双击托盘图标**（或右键 → 设置时间…）修改时间，默认 `07:00` 切浅色、`18:00` 切深色。
4. 程序已在运行时再次双击 exe，会直接弹出设置窗口，不会开第二个实例。

右键菜单：

| 菜单项 | 作用 |
| --- | --- |
| 立即切换为浅色 / 深色 | 手动切一次，到下一个时间点自动恢复自动模式 |
| 开启自动切换 | 勾选时按时间自动切换；取消勾选则暂停（状态会保存） |
| 开机自动启动 | 勾选时登录后自动启动（状态会保存） |
| 设置时间… | 修改两个时间点 |
| 强制刷新 | 副屏任务栏没跟着变色时点一下 |
| 关于… | 版本、仓库地址、配置/日志路径 |
| 退出 | 退出程序（不再自动切换） |

> 关掉设置窗口**不会**退出程序（它回到托盘继续工作）；要真正退出请用右键菜单的「退出」。
>
> Windows 11 默认把新托盘图标收进 `^` 折叠区。如果看不到图标，点任务栏的 `^`，或到「设置 → 个性化 → 任务栏 → 其他系统托盘图标」里把它打开。

## 行为细节

- 切换的是「应用模式」+「系统模式」：`AppsUseLightTheme`、`SystemUsesLightTheme`，写完后向所有窗口广播 `WM_SETTINGCHANGE / ImmersiveColorSet`，任务栏、开始菜单、资源管理器立即跟变，不需要重启 explorer。
- 支持跨午夜配置（比如浅色 18:00、深色 07:00）；两个时间相同则不自动切换。
- 定时器直接睡到下一个切换点（最长 1 小时醒一次），不轮询；睡眠唤醒 / 解锁时立即校正。
- 设置窗口和托盘菜单顶部会显示下次切换时间；修改时间时实时预览。
- 每次切换后会广播 + 重绘所有屏幕任务栏，0.7 秒后重复一遍。
- 早期 C# 版的空闲开销为：CPU 0 ms / 分钟，内存约 29 MB。v2.0 Rust 版在本机的实测见下表。

| 指标（空闲托盘） | .NET v1.0.2 | Rust v2.0.2 |
| --- | ---: | ---: |
| 专用工作集（任务管理器“内存”） | 15.32 MB | 1.29 MB |
| 完整工作集（含共享页） | 57.43 MB | 12.17 MB |
| 私有提交 | 32.42 MB | 1.80 MB |
| 句柄 / 线程 | 375 / 5 | 159 / 5 |
| 10 秒空闲 CPU | 0 ms | 0 ms |

> 数据来自同一台 Windows 11 机器的实测；打开过设置/关于窗口后 Rust 版工作集约 19.9 MB、专用工作集约 1.8 MB，重启后回落。

## 构建

需要 Windows + Rust（2024 edition，至少 1.85；本机用 1.100.1）以及 MinGW-w64 binutils（`as.exe`、`windres.exe`）。本机使用 `x86_64-pc-windows-gnu` 工具链：

```powershell
powershell -ExecutionPolicy Bypass -File .\build.ps1
```

输出为 `dist\MiniThemeSwitch-v2.0.2.exe`。

- 构建脚本编译 `app.rc`（图标 + 版本信息）并把资源对象链接进最终 exe，所以请用 `build.ps1` 而不是直接 `cargo build`。
- `tools\dlltool_wrapper.rs` 是本机 GNU 工具链的一个兼容包装：rustc 调用 dlltool 时会传一个 dlltool 无法在 Windows 上使用的 `--temp-prefix`，包装器去掉它并显式指定 `as.exe`。
- 构建输出目录使用较短的 `D:\mts-rust-target`，以避开 Windows 260 字符路径限制；可用环境变量 `MTS_RUST_TARGET_DIR` 覆盖。

运行时直接依赖 3 个 crate：`windows-sys`（Win32 API 绑定）、`winreg`（注册表）、`chrono`（本地时间）。没有 GUI 框架：设置/关于窗口是原生 Win32 对话框，托盘菜单是系统菜单。
