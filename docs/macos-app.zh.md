# 在 Apple Silicon 上构建本地 Velto 应用

[English](macos-app.md) | 中文

## 构建并检查应用包

需要 Python 3.10 或更高版本、Git、Xcode 命令行工具、原生稳定版 Rust 工具链，以及已在本地备齐的锁定依赖。从仓库根目录执行以下命令，输出路径应位于已有目录中，且尚未被占用。

```sh
python3 tools/package_macos.py --output ./Velto.app
python3 tools/package_macos.py --verify ./Velto.app
```

[打包工具](../tools/package_macos.py)会调用一次 Cargo，锁定依赖并离线构建。默认将 `Velto.app` 放在 Cargo 报告的可执行文件旁。输出和核验的相对路径都以调用者的工作目录为起点。加上 `--release` 可使用 Cargo 的优化配置。工具不会覆盖已有目标。检查失败时，请排除原因后一起重新构建四个程序。

应用启动 `Contents/MacOS/velto-gui`。`velto-manager`、`velto-engine` 和 `velto-cli` 应与它位于同一目录。Manager 会核验相邻程序和受管桌面的身份。跨应用包单独复制可执行文件可能导致核验失败。应用包不含外部插件或 Windows DLL。

`--verify` 无需运行 Cargo 或 Velto，即可检查本地目录结构、Mach-O 架构、最低 macOS 版本、构建 ID、时间戳、文件哈希、Finder 事件处理器、文档类型声明和本地化资源。它还会检查引擎内嵌的 `__TEXT,__info_plist`，确认标识符为 `org.velto.engine`，且麦克风英文用途说明与应用一致。这些[静态检查](../tools/test_package_macos.py)能发现混用或不完整的构建，无法认证发布者身份，也无法证明 macOS 会投递事件或授予访问权限。

## 打开和重新打开工程

- 不选工程包直接打开 Velto 会进入起始页。重新打开正在运行的应用时，Velto 请求聚焦主窗口，不会重复上次打开工程的请求。
- 在访达中选中 `.veltopack` 文件，在**打开方式**中选择 **Velto**。Velto 会注册为该文件类型的备选编辑器。要更改或恢复默认应用，请选择**显示简介**，在**打开方式**中选择所需应用，再点**全部更改**。Velto 启动时不会重置这项偏好。
- [访达事件处理器](../ui/src/start_page/finder.m)把已有工程包排队交给[桌面交接逻辑](../ui/src/start_page/finder.rs)。[Manager](../manager/src/manager.rs)可以复用相符的会话或另开窗口。已有编辑器仍连接原会话。单独的 `.velto` 文件和目录都不能作为工程入口。
- 请求只包含 `open_session`、工程包绝对路径和 `desktop: true`。它不会新建缺失的工程包、认领所有权，或转发凭据、设置和媒体目录授权。媒体目录授权不一致时，会话可能拒绝复用。起始页会等到同一工程包的桌面得到确认后才关闭。若回复丢失，请先查看**设置 → 会话**，再手动重试。

## 麦克风访问与发布前提

应用提供[英文](../assets/locales/macos/en.lproj/InfoPlist.strings)和[简体中文](../assets/locales/macos/zh-Hans.lproj/InfoPlist.strings)的 `NSMicrophoneUsageDescription`。Velto 使用麦克风来监听和录制你设为待录的输入。授权由 macOS 控制。打开工程不会授予对输入、脚本、插件或外部媒体目录的访问权限。

分发前，应在测试 Mac 上验证冷启动和运行中接收访达事件、会话复用、窗口聚焦、默认应用选择，以及麦克风授权和拒绝流程。签名身份、强化运行时权限、嵌套代码签名、公证、公证票据装订、Gatekeeper、安装和更新需要另行核验。本地打包工具不执行这些发布步骤。
