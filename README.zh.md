# Velto

[English](README.md) | 中文

[文档首页](docs/README.zh.md) · [界面导览](docs/studio.zh.md) · [用户手册](docs/guide.zh.md) · [脚本与自动化](docs/automation.zh.md) · [模块地图](docs/codebase/STRUCTURE.zh.md)

Velto 是一个用 Rust 编写的数字音频工作站原型。打开 `.veltopack` 工程包后，可以在源文本面板或 egui 工作区中编辑编排。工作区中的面板可以停靠或分离。桌面端、命令行和通过 MCP 接入的 AI 助手可以加入同一个[引擎会话](docs/codebase/ARCHITECTURE.zh.md)。

要把工程和素材打成一个文件分享，请打开**文件**菜单，选择**保存副本…**，再选**直接复制**。在同一台电脑上使用时，[工程包](docs/project-packages.zh.md)也可以通过软链接引用外部原件。

## 在 Windows 上试用

如果已部署 Velto，在文件资源管理器中双击 `target/use/velto-gui.exe` 即可打开起始页，不会弹出终端窗口。选择**新建工程**、**打开工程**，或从**最近工程**中选择一项。选定工程包后，桌面端才会在后台启动或复用 `velto-manager.exe`。管理器为该工程启动或复用 `velto-engine.exe` 会话，打开编辑界面。启动失败时，起始页会显示错误，你可以重试或选择其他工程。

运行 `velto-gui.exe --port N` 可直连端口 `N` 上已启动的引擎。双击已关联的 `.veltopack` 文件会直接打开该工程包。

首次构建需要近期稳定版 Rust 和 Cargo。在仓库根目录打开 Windows PowerShell 5.1 或 PowerShell 7，运行启动脚本。

```powershell
.\tools\Start-Velto.ps1
```

省略 `-Project` 时，启动器会打开 `%LOCALAPPDATA%\Velto\Projects\Sketch.veltopack` 中的 Glass Tide。首次使用时，启动器会校验[出厂工程包](assets/templates/Sketch.veltopack)并在该位置创建可编辑副本。以后启动时会复用这份副本。

启动器默认以[受管会话](docs/collaboration.zh.md)打开工程包，收到管理器响应后即返回。有直接编辑权限的所有者和编辑者默认共享待保存的修改。撤销按工作区的编辑顺序进行。你下一次撤销的可能是他人的修改。窗口按钮旁的小圆点表示有尚未应用的源码修改，或工作区中有尚未保存的修改。

- 请先核对工作区中所有人待保存的修改，再从**文件**菜单选择**保存**。保存会将整个工作区的修改写入 `.veltopack`，有改动时生成 Git 提交。所有者默认可保存，编辑者需要显式获得保存权限。
- 如需审核，请在**设置**中打开**协作**。在**我的草稿**中填写提案标题并选择**提交审核**。提案通过后，审核过的修改才会发布。贡献者通过提案发布修改。
- 关闭时，如有本地源码修改，请先选择**应用到我的草稿**。然后选择**提交到工程**来发布，或选择**保留我的草稿**以便稍后在本机继续编辑。保留草稿需要持久工程 ID。请在本机以同一获授权身份重新打开原工程包，选择同一工作区。[历史上限](docs/studio.zh.md)决定 Velto 能保留多少撤销和重做记录。

如果界面提供**恢复到我的草稿**选项，请在保存副本前检查恢复的内容。旧的共享工作区可能包含他人的修改。如果 Velto 无法核实原工程包的版本，请在**文件**菜单选择**保存副本…**，将隔离草稿另存为新工程包。

如果工程包缺失但对应的 `.workspace` 目录仍在，启动器会停止，以便你[恢复编辑内容](docs/project-packages.zh.md)。用 `-Project` 指定要打开的路径即可跳过 Sketch 初始化。要继续编辑仓库里的旧副本，也可用这个参数指定副本路径。启动器会保留原副本及其恢复目录。

启动器默认在 `target/debug` 增量构建工作区。确认桌面端、CLI、管理器和引擎的版本一致后，启动器将它们部署到 `target/use`，再从这里启动 Velto。以后加上 `-UseExisting` 就能校验并复用这套程序，无需 Cargo 或 VST3 SDK。

部署后的桌面端会尝试为当前 Windows 账户自动关联 `.veltopack`。打开**设置**中的**工程包**，即可[检查或关闭文件关联](docs/project-packages.zh.md)。

打开**设置**中的**会话**即可共享工程。每条连接在绑定时选择工作区，初始选区各自独立。有直接编辑权限的所有者和编辑者也可选择独立工作区。贡献者、审核者和查看者各自隔离。仅凭相同的显示名称无法获得访问权限。各参与者保存、保留或丢弃待处理的修改并断开连接后，可通过**会话**或 `close_session` 关闭该会话。

显式传入 `-Port` 会启动固定端口的普通会话。所有客户端共享同一个单用户工作区、选区和历史。

### 打开示例或新建工程

运行 `.\tools\Start-Velto.ps1 -Project .\examples\FL-Studio.veltopack`，查看[三条轨道如何共用一件乐器](docs/fl-studio.zh.md)。[Media](examples/Media.veltopack) 包含静音占位素材。[Controls](examples/adapters/controls/Controls.veltopack)、[Editor](examples/adapters/editor/Editor.veltopack) 和 [Offline](examples/adapters/offline/Offline.veltopack) 各自与配套的适配器清单位于同一目录。

运行启动脚本后，用配套的 CLI 新建工程包并打开桌面端。管理器会分配端口。`create: true` 要求提供尚未使用的绝对路径，文件已存在时会报错。

```powershell
$project = Join-Path $env:TEMP "Duo-$([guid]::NewGuid()).veltopack"
@{ project = $project; desktop = $true; create = $true } |
    ConvertTo-Json -Compress | .\target\use\velto-cli.exe manage open_session -
.\target\use\velto-cli.exe manage list_sessions
```

要重新打开工程包，在同一终端运行 `.\tools\Start-Velto.ps1 -Project $project`。如何将客户端绑定到会话，见[协作指南](docs/collaboration.zh.md)。

默认界面语言为英文。打开 **Settings** 中的 **General**，将 **Language** 设为简体中文。未指定 `-Settings` 时，语言偏好默认保存在本机的 `%APPDATA%\Velto\settings.json`。

只能用 `.veltopack` 文件打开工程。工程包或导出的归档目录中的 `project.velto` 是内部文本。要生成可打开的工程副本，请用 `pack_project`。请另行备份链接引用的原件。详见[工程存储与恢复](docs/codebase/INTEGRATIONS.zh.md)。

## 可以编辑哪些内容

你可以在钢琴卷帘或步进编辑器里编排音符，链接[自动化曲线](docs/curve-links.zh.md)、[录制 MIDI](docs/midi-recording.zh.md)，以及[分轨导出 WAV 或 AIFF](docs/export-formats.zh.md)。在启动脚本打开的桌面中，可以直接从设置选择 [MIDI 端口](docs/midi-ports.zh.md)或准备[录音输入](docs/devices.zh.md)，无需启动参数。

你可以裁剪、拆分媒体片段，编辑淡入淡出、音高、拉伸和 Warp 锚点。工程会保存这些设置，原件保持不变。基础播放和导出前，请先[加载素材](docs/guide.zh.md)。Velto 在工程包内生成的素材无需通过 CLI 授权目录。访问外部原件仍需授权。预览会跳过不支持的处理并提示受影响的片段，导出会拒绝相关任务。Velto 在 Windows x64 和 macOS arm64 上均可查找 VST2、VST3 和 CLAP 模块。扫描设置见 [Windows 插件发现指南](docs/plugin-discovery.zh.md)。Velto 也能保存[离线插件状态](docs/plugin-history.zh.md)。可选的 [VST3 宿主](docs/plugin-host.zh.md)需要匹配的桥接库。在 Windows x64 上，引擎启动的桌面端默认信任本机插件。独立启动的 GUI 或 CLI 需要本机批准，或已有与请求匹配的授权记录。在 macOS arm64 上，每次打开 CLAP 或 VST2 原生编辑器都要单独批准。兼容性取决于具体插件。

## 开发与验证

```powershell
cargo build --workspace --locked
cargo test --workspace --locked
python .\tools\e2e.py --gui
```

端到端测试需要 Python 3.10 或更高版本。测试在临时工程中模拟 egui 输入，核对 GUI、CLI 和 MCP 的行为。上面的命令包含离线 WAV 导出。`--no-audio` 的检查范围见[测试与验证](docs/codebase/TESTING.zh.md)。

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
