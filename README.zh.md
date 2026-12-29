# Velto

[English](README.md) | 中文

[文档首页](docs/README.zh.md) · [界面导览](docs/studio.zh.md) · [用户手册](docs/guide.zh.md) · [脚本与自动化](docs/automation.zh.md) · [模块地图](docs/codebase/STRUCTURE.zh.md)

Velto 是一个用 Rust 编写的数字音频工作站原型。你可以用文本编辑器修改编排，也可以在可定制的 egui 工作区里编辑，按需停靠或分离面板。在普通会话中，桌面端、命令行和通过 MCP 接入的 AI 助手共享同一个[引擎会话](docs/codebase/ARCHITECTURE.zh.md)，共用选区、播放位置和撤销记录。

要把工程和素材打成一个文件分享，请选择**文件 → 另存为工程包 (.veltopack) → 直接复制**。在同一台电脑上使用时，[工程包](docs/project-packages.zh.md)也可以通过软链接引用外部原件。

## 在 Windows 上试用

首次构建需要近期稳定版 Rust 和 Cargo。在仓库根目录打开 Windows PowerShell 5.1 或 PowerShell 7，运行启动脚本。

```powershell
.\tools\Start-Velto.ps1
```

省略 `-Project` 时，脚本会打开 Glass Tide 示例工程包 `examples/Sketch.veltopack`。如果工程包不存在，脚本会校验内置模板并用它创建工程包。已有工程包会直接复用，独立的文本示例保持不变。请用**文件 → 保存当前工程包**保留修改。仅关闭窗口不会保存修改。

脚本默认在 `target/debug` 增量构建工作区，核对引擎、界面和 CLI 的版本一致后，将它们发布到 `target/use`，再从这里启动 Velto。以后加上 `-UseExisting` 就能校验并复用这套程序，无需 Cargo 或 VST3 SDK。

部署后的桌面端会尝试为当前 Windows 账户自动关联 `.veltopack`。可在**设置 → 工程包**中[检查或关闭文件关联](docs/project-packages.zh.md)。

脚本以[受管会话](docs/collaboration.zh.md)打开工程包，收到管理器响应后即返回。可在**设置 → 会话**中共享工程，每位参与者默认有独立的选区。保存并断开各客户端后，通过**会话**或 `close_session` 关闭该会话。

### 试用文本工程和命令行

要在固定端口启动普通会话，请显式指定 `.velto` 文件。编辑会直接写回该文件。以下命令使用[文本示例](examples/Sketch.velto)的临时副本和独立设置。

```powershell
$demo = Join-Path $env:TEMP "Velto-$([guid]::NewGuid())"
New-Item -ItemType Directory -Path $demo | Out-Null
Copy-Item -LiteralPath .\examples\Sketch.velto -Destination $demo
.\tools\Start-Velto.ps1 -Project "$demo\Sketch.velto" -Settings "$demo\settings.json"
```

标题栏显示 Git 提交号和 UTC 构建时间。用文本编辑器打开工程的临时副本，把 `tempo 108` 改为 `tempo 120`，保存后就能看到界面顶部的 BPM 更新。若想以受管模式打开文本工程，请加上 `-Managed`，跳过下方的固定端口步骤。

以下固定端口步骤适用于普通会话。关闭窗口后引擎仍会运行。在 Windows x64 上，可在第二个终端将 `$demo` 换成原临时目录的实际路径，只重跑最后一条启动命令，在匹配的会话中重新打开界面。回到原终端按 Ctrl+C 可停止引擎。

若默认端口 `47351` 上的会话不兼容或由其他程序占用，请改用空闲端口。例如，给启动脚本加上 `-Port 47352`，并在每个命令行操作名或 `mcp` 子命令前加上 `--port 47352`。

在第二个 PowerShell 终端进入仓库根目录，用同一版本的 CLI 把播放头移到第二小节。

```powershell
'{"beat":4}' | .\target\use\velto.exe seek -
.\target\use\velto.exe status
```

默认界面语言为英文。在 **Settings → General → Language** 切换简体中文。未指定 `-Settings` 时，语言偏好默认保存在本机的 `%APPDATA%\Velto\settings.json`。

**迁移文本工程时，请一并保留同目录下的 `.velto-resources` 目录**，其中保存资源版本和离线插件状态。UTF-8 编码的 `.velto` 文件保存编排，按路径引用独立的媒体文件，包括录制的 WAV。请另行备份这些原件。详见[工程存储与恢复](docs/codebase/INTEGRATIONS.zh.md)。

## 可以编辑哪些内容

你可以在钢琴卷帘或步进编辑器里编排音符，链接[自动化曲线](docs/curve-links.zh.md)、[录制 MIDI](docs/midi-recording.zh.md)，以及[分轨导出 WAV 或 AIFF](docs/export-formats.zh.md)。在启动脚本打开的桌面中，可以直接从设置选择 [MIDI 端口](docs/midi-ports.zh.md)或准备[录音输入](docs/devices.zh.md)，无需启动参数。

你可以裁剪、拆分媒体片段，编辑淡入淡出、音高、拉伸和 Warp 锚点。工程会保存这些设置，原件保持不变。基础播放和导出前，请从授权目录[加载素材](docs/guide.zh.md)。预览会跳过不支持的处理并提示受影响的片段，导出会拒绝相关任务。Velto 支持在 Windows x64 上[查找 VST2、VST3 和 CLAP 模块](docs/plugin-discovery.zh.md)，也能保存[离线插件状态](docs/plugin-history.zh.md)。可选的 [VST3 宿主](docs/plugin-host.zh.md)需要匹配的桥接库。引擎启动的桌面默认信任本机插件。其他 GUI 或 CLI 的启动请求仍需本机确认。兼容性取决于具体插件。

## 开发与验证

```powershell
cargo build --workspace --locked
cargo test --workspace --locked
python .\tools\e2e.py --gui
```

端到端测试使用 Python 3.10 或更新版本，在临时工程中模拟 egui 输入，核对 GUI、CLI 和 MCP 的行为。上面的命令包含离线 WAV 导出。`--no-audio` 的检查范围见[测试与验证](docs/codebase/TESTING.zh.md)。

| 目录 | 内容 |
| --- | --- |
| [engine](engine/) | 工程文件、资源、命令、历史、音频图、设备和导出 |
| [protocol](protocol/) | 共享数据类型、时间换算、路由、曲线和 WebSocket 客户端 |
| [ui](ui/) | eframe 原生窗口、egui 编辑器和自定义面板 |
| [cli](cli/) | 命令行客户端、持久会话和 MCP 标准输入输出桥接 |
| [docs](docs/README.zh.md) | 界面操作、工程语法、架构与模块说明 |
| [assets](assets/) | 图标、字标、翻译和出厂键位绑定 |
| [tools](tools/) | 启动脚本、Python 和 JavaScript SDK、验证脚本 |
| [examples](examples/) | 示例工程 |

[技术栈与启动](docs/codebase/STACK.zh.md)列出了各项依赖，[开发约定](AGENTS.zh.md)介绍了双语文档的维护流程。安装文档检查依赖后，运行 `python .\tools\doc_sync.py` 即可检查全部文档。
