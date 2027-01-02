# Velto

[English](guide.md) | 中文

[文档首页](README.zh.md) · [界面导览](studio.zh.md) · [项目首页](../README.zh.md)

Velto 是用 Rust 编写的数字音频工作站原型。`.veltopack` 内含 UTF-8 工程文本、资源索引及内嵌文件。可在**源码**或图形面板中编辑速度、拍号、段落、音符、编排、音色和混音设置。应用草稿会更新工作副本，之后请保存工程包。

GUI、CLI 和 MCP 可以共用同一个会话。每个 `velto-engine` 进程一次管理一份工程，负责文件读写、校验、撤销、播放和选择。原生 egui 桌面应用通过 eframe 运行，向引擎发送的命令与 CLI 和 MCP 桥接程序相同。即使关闭桌面窗口，也可以用命令行或 AI 编辑和试听。

## 在 PowerShell 中启动

安装支持 2024 版且带 Cargo 的近期稳定版 Rust 工具链。Windows 用户可按[快速上手](../README.zh.md)打开[出厂示例](../assets/templates/Sketch.veltopack)的副本。启动器仅在 `%LOCALAPPDATA%\Velto\Projects\Sketch.veltopack` 不存在时创建它。

在 Windows PowerShell 5.1 或 PowerShell 7 中运行 `.\tools\Start-Velto.ps1`，脚本会调用 Cargo 增量构建当前工作区。程序默认输出到 `target/debug`，构建缓存另存于 `target/integration-build`。脚本按 Cargo 返回的路径核对 GUI、CLI、管理器和引擎的构建 ID、提交号和构建时间，确认一致后再复制。副本校验通过后，脚本将这套程序发布到 `target/use`，并从这里启动 Velto。构建或校验失败时停止启动。

部署后，双击 `target/use/velto-gui.exe` 可在[起始页](../README.zh.md)新建工程、打开已有工程或选择最近工程。选定工程包后，桌面端才会联系 `velto-manager.exe`。显式传入 `--port` 时，桌面端会跳过起始页，直连引擎。

启动器默认在[受管会话](collaboration.zh.md)中打开[工程包](project-packages.zh.md)。用 `-Create -Project .\New.veltopack` 新建工程包。再次打开已打开的文件会聚焦其会话。需要跨工程操作时，配置一次 `.\target\use\velto-cli.exe mcp --manager`，逐个绑定会话，后续请求携带 `session_id`。在**设置 → 会话**中管理已打开的工程。

如果原部署中没有 `velto-manager.exe`，升级时先运行一次不带 `-UseExisting` 的启动脚本，部署全部四个程序。以后可加上 `-UseExisting` 跳过构建。脚本会核对 `target/use/velto-launch.json`、文件哈希和构建信息，无需 Cargo 或 VST3 SDK。启动参数以本次传入的值为准。若副本缺失或损坏，去掉 `-UseExisting` 后重试。若清单无效或目录中有清单以外的文件，先将该目录移到别处。

- 若另一个启动脚本持有锁，等它准备好文件后再试。
- 若会话占用 `target/use` 导致无法更新，可用 `-UseExisting` 复用现有副本，或保存工作并在原终端停止会话后再更新。换端口无法解除文件锁。
- 若 Cargo 输出文件被锁定，先保存工作并停止占用文件的进程，或在 `target/use` 之外为 `CARGO_TARGET_DIR` 和 `CARGO_BUILD_BUILD_DIR` 分别指定独立目录。验证时保留这些设置。启动目录保持不变。

直连时，请保持启动终端打开。在第二个终端进入仓库根目录，CLI 和 MCP 都使用 `.\target\use\velto-cli.exe`，端口与引擎一致。

点击 Velto 标志可对照界面和引擎的提交号与 UTC 构建时间。版本未知或不一致时，标题栏会显示提示。在部署目录中运行 `.\velto-manager.exe --build-info` 可查看管理器的构建信息。四个程序都支持单独传入 `--build-info`，打印 `id`、`commit` 和 `built_at`，不会打开窗口或工程。用 `status`、`get` 或 `sync` 返回的 `result.build.id` 对照本机构建 ID。从压缩包解出的源码可能没有 Git 信息。

在 Windows x64 上直连时，在第二个终端用原参数重跑启动命令可重新打开已关闭的界面。若第一个终端用了局部变量，请换成实际路径。正在运行的引擎通过专用通道核对程序路径、Windows 登录会话、构建版本、当前工程、设置路径、动作清单和启动权限。已打开的匹配窗口会保留，引擎仍由原终端控制。无界面引擎、手动授予适配器权限的引擎、旧版本或无关服务无法复用。若核验失败，请先查看原终端再选择其他端口。避免同时在两个会话编辑同一文件。

用 `-Project` 打开已有 `.veltopack`，用 `-Settings` 指定设置 JSON 文件，用 `-MediaDir` 指定授权素材目录。相对路径以调用目录为基准。在设置中选择[插件搜索目录](plugin-discovery.zh.md)。如果指定 `-Port`、动作清单，或显式覆盖设备或插件设置，启动器就会开启直连会话。使用这些选项时省略 `-Managed` 和 `-Create`。停止直连引擎前请先保存工程包。

直连时，启动脚本向引擎传入 `--desktop`。引擎会启动同目录的配套 GUI，并为[原生编辑器快捷键](plugin-history.zh.md)建立专用管道。手动启动时，如需使用这些快捷键，请在下方引擎命令末尾加上 `--desktop`，跳过单独启动 GUI 的命令。单独启动的 GUI 仍可使用自身的快捷键。

手动直连时，请从同一个 Cargo 输出目录（默认为 `target/debug`）运行引擎、GUI 和 CLI。在第一个终端进入仓库根目录，构建工作区，用独立的设置文件打开工程的临时副本。

```powershell
cargo build --workspace --locked
$demo = Join-Path $env:TEMP "Velto-$([guid]::NewGuid())"
Copy-Item -LiteralPath .\assets\templates\Sketch.veltopack -Destination "$demo.veltopack"
.\target\debug\velto-engine.exe "$demo.veltopack" --port 47351 --settings "$demo.json"
```

在第二个终端打开 GUI。

```powershell
.\target\debug\velto-gui.exe --port 47351
```

GUI 默认使用英文。打开 **Settings → General → Language**（中文界面为 **设置 → 常规 → 语言**）即可在简体中文和英文之间切换。共用同一份设置文件的窗口会同步切换语言。桌面界面的译文来自 [assets/locales](../assets/locales/) 中的资源文件。API 参数说明和引擎诊断使用英文。

若使用上例中端口为 `47351` 的直连会话，请在另一终端设置 `$velto = '.\target\debug\velto-cli.exe'`。启动器通常由管理器分配端口，此时请运行 `velto-cli session --manager`，调用 `list_sessions` 并按[协作指南](collaboration.zh.md)绑定所选会话。

```powershell
$OutputEncoding = [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
& $velto --help
& $velto describe
& $velto get
'{"beat":4}' | & $velto seek -
& $velto status
& $velto play
& $velto pause
& $velto stop
```

在**源码**布局中打开**工程源码 → 原始源码**，编辑 `tempo`，点击**保存到工程**将草稿应用到工作副本。重新调用 `get` 核对 `result.document.project.tempo`，再选择**文件 → 保存**，或用最新修订号调用 `save_package`。`result.document.file` 指向二进制工程包，切勿向该路径写入纯文本。

## 在 Apple Silicon Mac 上使用启动页和管理器

按[本机构建与检查步骤](macos-app.zh.md)将四个程序打入同一个 `Velto.app`。打开应用可进入启动页，也可在 Finder 中用 Velto 打开已有的 `.veltopack`。管理器可复用匹配的会话。新建工程请使用启动页，Finder 不会新建文件，也不传递媒体目录授权。若未收到交接回复，请先在**设置 → 会话**中核对，再决定是否重试。

外部媒体目录按行授权，保留名称末尾的空格。选择器会拒绝含换行的目录。管理器、最近工程、托管历史和账户密钥使用系统登记的主目录，修改 `HOME` 或 `--settings` 无法隔离这些数据。若旧版中断后留下的工作区因权限过宽被拒绝，请保留工程包和整个 `.veltopack.workspace` 目录，包括所有者记录和草稿。不要改权限、删除或覆盖原件。

同一账户一次只允许一个引擎占用实时设备。首次请求输入时，请阅读麦克风用途说明。系统批准后需再次手动启用输入。若设备、有效采样率或通道布局无法确认，请刷新后重新选择。CoreMIDI 端口按方向和唯一标识匹配，重名端口不会自动接替原路由。

原生 Rust 扩展要求经审核并明确授权的 macOS arm64 `.dylib`，在引擎进程内运行。插件使用单独的工作进程。请选择原生 Mac 插件包或[已注册的 AUv2 和 AUv3 插件](audio-units.zh.md)。Windows DLL 无法使用。CLAP 和 VST2 的[原生编辑器](macos-plugin-editor.zh.md)每次打开都需单独确认。当前构建禁用 VST3 编辑器和 [ARA 文档](macos-ara.zh.md)。对已有 ARA 绑定，仍可旁通或确认移除。

## 在 Apple Silicon Mac 上直连引擎

准备好 Xcode 命令行工具、可通过 `PATH` 找到的 Git 和近期稳定版 Rust 工具链。运行 `rustc -vV`，确认主机目标为 `aarch64-apple-darwin`。在仓库根目录一起构建引擎和 GUI。示例使用 Cargo 默认输出目录，工程副本、设置文件和主目录均为临时创建。

```sh
cargo build --locked -p velto-engine -p velto-ui --bins &&
demo=$(mktemp -d) && demo=$(cd "$demo" && pwd -P) &&
cp assets/templates/Sketch.veltopack "$demo/Sketch.veltopack" &&
HOME="$demo" target/debug/velto-engine "$demo/Sketch.veltopack" --settings "$demo/settings.json" --port 47351
```

等引擎打印出本机回环地址后，在另一个终端进入仓库根目录，连接同一端口。如果引擎无法绑定端口，请将两条命令中的端口改为同一个空闲端口。此直连流程跳过启动页和管理器。

```sh
target/debug/velto-gui --port 47351
```

关闭 GUI 和停止引擎前，请先选择**文件 → 保存**。保存改动时，引擎会将本机 Git 历史写入 `$HOME/Library/Application Support/Velto/Versions`。引擎会检查主目录及其下这条路径中的各级目录是否都归当前用户所有，且组用户和其他用户都没有写权限。路径中不能有符号链接。示例中的历史保存在 `$demo` 下。若要在重开工程副本时保留历史，请沿用同一目录，只重新运行引擎和 GUI 命令。`--settings` 只指定偏好设置文件，历史位置与它无关。

## 受管会话中的工作区

在[受管会话](collaboration.zh.md)中，每次调用 `bind_session` 时都可以选择 `workspace`。可直接编辑的所有者和编辑者默认使用 `"shared"`，也可以选择 `"independent"`。贡献者、审核者和查看者各自隔离。显示名称不授予任何权限。使用固定端口直连时，所有客户端共用一份工作副本、选区和撤销历史。

- **共享工作区。** 不同 Actor 可以看到相同的待保存修改，共用撤销和重做栈。每条连接有自己的选区。保存可能会发布整个工作区的修改。
- **独立工作区。** 编辑和历史与共享工作区分开。要继续之前的编辑，请以同一 Actor 的身份通过验证，并选择同一工作区。权限允许时，使用相同凭据的另一条连接可以选择不同的工作区。

**核对修订号。** 在已绑定的连接上调用 `get` 或 `sync`。即使 `sync` 返回 `document: null`，也要检查 `draft` 中的已保存版本是否更新。单独调用 `draft_status` 时，下列字段直接位于 `result` 下。

| 字段 | 含义 |
| --- | --- |
| `workspace`、`can_save` | 实际使用的工作区及是否有权保存工程包。 |
| `revision`、`dirty` | 当前工作区修订号及是否有未保存的修改。编辑、撤销、审核和保存时使用此修订号。 |
| `base_revision`、`shared_revision`、`behind` | 草稿所基于的已保存版本、最新保存版本以及草稿是否落后。 |

用 `shared_snapshot` 可读取已保存的文档进行比较，无需切换视图。若草稿落后，请用工作区 `revision` 和 `preview: true` 调用 `sync_workspace`。核对 `diff` 和 `changed` 后，沿用预演时的修订号，改传 `preview: false`，将最新保存版本合入工作区并保留草稿修改。下一步操作使用返回的 `revision`。遇到冲突时，请先比较两个版本再试。

**处理待保存的修改。** 应用源码或执行事务会更新工作区。只有在你保存或审核者接受草稿提案后，引擎才会将这些修改写入共享工程包。

- 要稍后在本机继续编辑，请用 `keep_draft`。请用同一账户从原路径重新打开同一工程包，选择同一工作区。独立工作区需要已保存的工程 ID 和原参与者凭据。没有已保存的 ID 时，共享工作区只能在未经改动的原文件上恢复，凭据和授权不会随之恢复。有修改的草稿在保留后仍标记为 `dirty`。
- 要发布修改，请选择**文件 → 保存**或调用 `save_package`。所有者默认拥有 `save`，编辑者须显式获授这项能力。引擎会复核权限、影响范围和原工程包。互不影响的修改可以合并。若同一音符的修改发生冲突，或工程包已被外部程序替换，整次保存都会被拒绝，草稿仍可访问。有改动时保存会生成 Git 提交，并保留撤销和重做记录。可以用可选字符串 `message` 填写提交说明。

**保存**（默认 Ctrl+S）将全部待保存修改直接写回当前工程包。在共享工作区中，这也包括其他人的修改。**另存为…**（默认 Ctrl+Shift+S）会先预览目标。确认后，Velto 会创建独立工程并切换到新窗口。新工程从空的撤销和重做历史开始。原工程保持打开，待保存的修改和历史不变。若新包已创建但无法切换，请先查看**设置 → 会话**。**保存副本…**默认未绑定快捷键，创建独立包后仍编辑原工程。菜单提示以当前绑定为准。
- 要请他人审核，请用 `submit_draft`。贡献者通过这种方式发布。每个提案版本固定一份文本差异。作者可更新或撤回待审草稿提案。接受前请核对具体版本。接受时不会一并发布作者后续的编辑或审核者待保存的修改。审核和关闭选项见[界面导览](studio.zh.md)。
- 要重新开始，请查看 `can_discard_own`，再调用 `discard_draft` 并传入 `only_mine: true`。引擎会在重新载入已保存版本前再次检查。在共享工作区中，你必须有管理权限，且是唯一在线的编辑者。全部待保存修改和保留的历史步骤都必须属于你。省略这项保护时，管理者可以丢弃该工作区内所有人的修改。其他工作区保留各自的草稿。

**关闭受管工程。** 关闭 Studio 时，不会仅因[插件查找或扫描](plugin-discovery.zh.md)尚未结束而要求额外确认。若工程或源码有未保存的修改，Studio 仍会询问如何处理。批量扫描时，引擎可以完成当前扫描，但 Studio 会逐个发送扫描请求。要扫描余下的模块，请保持 Studio 打开。

关闭前，已验证的桌面端用当前 `revision` 调用 `check_plugin_exit`。`other_clients` 为真时，引擎跳过最后一个客户端退出前的检查，会话继续运行。在这种情况下，或是检查未发现问题时，`blocker` 和 `blocker_kind` 都为 null。否则，`blocker` 说明需要处理的问题，`blocker_kind` 标明类别，包括音频或 MIDI 录音等工作尚未结束（`work`）、[插件状态核验](plugin-host.zh.md)失败（`plugin_state`）或无法核实权限或工程（`verification`）。预检不会断开 MIDI 端口、停止工作进程或写入工程文件。

Studio 正常关闭且最后一位参与者断开后，引擎会等待正在进行的查找或扫描结束。无论任务成功还是失败，引擎都会重新[检查会话](collaboration.zh.md)，确认安全后便释放该工程的插件宿主并退出。其他工程和 Manager 仍可使用。独立引擎沿用原有生命周期。

## 本机设置

在**设置 → 音频设备**中选择输入、输出、采样率、缓冲大小和通道。引擎启动的桌面可以直接准备输入、监听和[录音或切入录音](devices.zh.md)，无需启动参数。准备输入和录音均由你手动发起，系统的麦克风权限仍然生效。要向其他本机客户端开放输入，请用 `-AllowAudioInput` 或 `--allow-audio-input`。如还要开放录音，请改用 `-AllowAudioRecording` 或 `--allow-audio-recording`。

Windows 默认使用 WASAPI。每次启动引擎后，若要使用 [ASIO](devices.zh.md)，请在首次使用前通过已验证的桌面刷新设备。刷新可能加载原生驱动。

引擎启动时，如果设置文件不存在，就会创建该文件。Windows 默认路径为 `%APPDATA%\Velto\settings.json`。上面的示例使用独立的临时 `.json` 文件。修改当前使用的文件并保存，引擎会自动重新加载设置。`en` 表示英文，`zh` 表示简体中文。新文件的默认内容如下。

```json
{"language":"en"}
```

在 PowerShell 中也可以读取当前设置和实际文件路径，或把共享配置改为中文。

```powershell
& $velto get_settings
'{"language":"zh"}' | & $velto set_settings -
```

工作区、自定义布局、工具栏、快捷键、主题、网格和鼠标操作的改动会自动保存在 `settings.desktop` 中。调用 `set_settings` 并传入 `desktop` 会替换整个对象。若想保留其中的部分字段，请先读取当前值。切换工程时，引擎还会在 `settings.recent` 中记录最近使用的工程路径，最多十条。这些设置独立于工程版本和撤销历史。

[分隔线](studio.zh.md)调整的栏高以逻辑点保存。在 `desktop.theme.canvas` 中，`velocity_height` 接受 36 至 180，设为 `null` 则自动调整。将 `velocity_collapsed` 设为 `true` 可在折叠时保留展开高度。`desktop.curves.lane_heights` 的外层键为已保存的工程 ID，内层键为曲线实例 ID。若尚未保存工程 ID，外层键用文件路径。各实例的高度可设为 72 至 2048 个逻辑点。删除某个实例的条目后，面板会根据 `desktop.curves.lane_height` 和可用空间自动调整该栏的高度。

将 `desktop.snap_mode` 设为 `grid`、`relative`、`magnetic` 或 `continuous`。网格间距 `desktop.grid` 以拍为单位，即使自由编辑也保持为正数。旧设置中的零间距会按 `continuous` 加载，显示间距为 0.25 拍。手势用法见[时间吸附](studio.zh.md)。直接调用 API 时，传入的拍位按原值使用。

桌面端按操作顺序**撤销**和**重做**工程编辑以及本地的网格间距和吸附模式调整，包括 `velto.toggle_snap`。例如，先改速度，再改网格，撤销一次会还原网格，再撤销一次才会还原速度。桌面端最多保留 20 步本地记录。临时绕过吸附和同步设置都不增加记录。切换会话或载入其他客户端改过的网格设置会清空本地记录。撤销工程编辑后若调整网格，本桌面端会舍弃之前的重做记录，共用这份历史的其他客户端仍可重做该工程编辑。

可在 `capabilities.time_snap` 中查看模式和上下文字段。具有 `ui.read` 权限的脚本可读取 `ctx.ui.grid`、`ctx.ui.snap_mode`、`ctx.ui.snap`（当前面板的时间吸附是否生效）和 `ctx.ui.snap_bypassed`（是否临时绕过吸附）。这些字段也能用于 `when` 条件，例如 `snap && snap_mode == relative`。客户端可调用 `get_context` 并传入 `fields: ["ui"]`。没有可用窗口时，界面上下文可能为 null。

在**设置 → 键盘与鼠标 → 鼠标**中分别配置**拖动音符**和**拖动片段**。对应字段是 `desktop.gestures.note_drag` 和 `desktop.gestures.clip_drag`。**显示起始位置**（`show_start`，默认 `true`）勾勒原位轮廓并显示起始拍位。**显示辅助线**（`show_guides`，默认 `false`）标出目标起点和终点，并显示两个拍位。音符的拍位从片段开头算起，片段的拍位从工程开头算起。这些设置只影响拖动预览。

有序列表 `desktop.mouse_bindings` 与键盘绑定共用 `key`、`command`、`when`、`enabled`、`priority` 和可选的 `args` 字段。例如，`{"key":"alt+double_left","command":"clip.open_piano","when":"mouseTarget == midi_clip && tool == select"}` 要求使用选择工具，按住 Alt 双击 MIDI 片段。冲突规则见[鼠标动作](studio.zh.md)，目标名称见[出厂绑定](../assets/mouse.json)。缺少列表时，Velto 会解析当前鼠标预设。只有没有保存过配置时才使用默认值。显式写入 `[]` 后，重启仍为空。

要配置[钢琴卷帘](studio.zh.md)，请在读出的桌面对象上修改 `desktop.piano_scale`。例如，`{"root":2,"mode":"natural_minor","outside":"dim","labels":"roots","spelling":"flats","snap":false}` 会突出显示 D 自然小调，并保留自由音高输入。根音编号从 0（C）到 11（B）。调式可选[键盘音阶名称](keyboard.zh.md)或 `custom`。自定义调式的 `intervals` 包含 12 个布尔值，从根音开始逐个半音排列，根音始终启用。`outside` 可选 `normal`、`dim` 或 `fold`，`labels` 可选 `all`、`roots`、`white` 或 `hidden`。`spelling` 可选 `sharps`、`flats`、`numbered` 或 `custom`。自定义音名 `names` 包含从 C 到 B 的 12 个字符串，空值沿用升号写法。桌面音高吸附不会改变 API 命令中明确指定的 MIDI 音高。

引擎运行期间，如果设置文件失效或被删除，引擎会保留上一次有效的设置。请查看 `result.settings_error`，在 `result.settings_file` 指定的路径修复或恢复文件，等引擎重新加载后再修改设置。

若要在不同会话中沿用同一份设置，可用 `--settings` 指定固定路径。例如，将第一个终端中的引擎启动命令换成下面这条。

```powershell
.\target\debug\velto-engine.exe "$demo.veltopack" --settings .\local-settings.json
```

## 一份完整的 Velto 1 文件

新建工程包。在**工程源码 → 原始源码**中保留原有的 `velto 1 id …` 首行，用下例 `velto 1` 之后的各行替换其余内容并应用草稿。片段从第 1 小节开始，将单音符音型重复两遍。编辑 `pattern test` 中的音符会同时改变两次重复。

```text
velto 1
title "Single-note test"
tempo 120
meter 4/4
bars 2

section 1 "Preview"

pattern test 1
  note 1:1 A4 1 80  // Start on beat one and hold for one beat
end

track keys "Test tone"
  color #7E92FC
  sound sine
  gain -12
  pan 0
  clip a 1:1 test repeat 2
end
finish
```

每行一条命令。允许空行、缩进和引号外的 `//` 注释。名称用双引号包裹。引号内的文本必须含有至少一个非空白字符，支持 Unicode 和 `\"`、`\\` 两种转义。ID 用 ASCII 字母或下划线开头，后续可含 ASCII 字母、数字、下划线和连字符，最多 128 字节。

| 位置 | 写法与约束 |
| --- | --- |
| 文件头 | 第一条命令为 `velto 1` 或 `velto 1 id project_id`。接下来 `title`、`tempo`、`meter`、`bars` 各一行，顺序任选。速度为 20–400 BPM，拍号分子为 1–32，分母为 1、2、4、8 或 16，工程长度为 1–4096 小节。 |
| 段落 | `section 起始小节 "名称"`。同一小节最多一个段落标记。 |
| 速度与拍号 | `tempo_point id bar:beat bpm [curve]` 的曲线可选 `step` 或 `linear`。`meter_point id bar numerator/denominator` 在小节起点变换拍号。速度和拍号的取值范围与文件头相同。 |
| 音型 | 用 `pattern id bars`（1–4096 个整小节）或 `pattern id beats length`（正拍数，最长 131,072 拍）开始一个包含 `note` 和 `step` 的代码块。例如 `pattern fill beats 2.75` 的长度为 2.75 拍。用 `end` 结束。 |
| 音符 | `note 小节:拍 音高 拍数 [力度] [id 标识符]`。音高可用 `C4`、`F#3`、`Bb2` 或 MIDI 数字 0–127。用 `+` 连写同时发声的音高。时长必须为正，不能超出音型。 |
| 步进 | `step 音高 "x... .... .... ...." [力度] [id 标识符]`。忽略空白，将整个音型等分。`x` 发声半格，`.` 休止。两种写法的力度均为 1–127，省略时为 96。 |
| 轨道 | 以 `track id "name"` 开始，以 `end` 结束。可选属性各占一行，且各写一次。`sound` 可选 `sine`、`triangle`、`saw`、`square`、`noise`。`color` 用 `#RRGGBB`。`gain` 为 −90 至 +12 dB，`pan` 为 −1 至 1，`mute` 和 `solo` 为 `true` 或 `false`。可把 `midi_channel` 设为 1 至 16，指定导出 MIDI 时的音符通道。 |
| 自动化点 | 在轨道内每行写一个 `point gain fade 1.5 -12 linear` 这样的点。依次填写 `gain` 或 `pan`、点 ID、从 0 起算的工程拍位置、参数值及通向下一个点的曲线类型 `linear` 或 `hold`。每个工程最多 20,000 个点。 |
| 共享曲线 | 在轨道和音型之外写入 `curve_source`、`curve_point` 和 `curve_instance`。各字段见下文的**共享曲线**。两类点共用工程上限。 |
| 输出 | 在轨道内写 `output @master` 输出到主总线（默认），或写 `output ID` 将信号送到另一条轨道。目标轨道可以混合输入信号和自身片段，也可以在文件后面定义。引擎会拒绝指向不存在的轨道、自身或形成环路的连接。 |
| 发送 | `send room pre bus -9` 增加一条名为 `room` 的并行路由，以 −9 dB 发送到轨道 `bus`。`pre` 在增益和声像之前取信号，`post` 在两者之后取信号。`send key post bus:input 0` 只送到 `bus` 上插入位 `input` 的侧链。 |
| 插入位 | `insert input 64` 在推子前名为 `input` 的位置预留 64 帧延迟。插入位按文本顺序执行，先于两种发送取信号的位置。空插入位不加载效果器。 |
| 模块网络 | 每个[网络](mixer-network.zh.md)占一行，以 `# velto-network` 开头，后接一个空格和一个紧凑的 JSON 对象。使用 `edit_network` 让声明与轨道、插入位、设备和路由保持一致。 |
| 片段 | 在轨道内写 `clip ID 小节:拍 音型ID [repeat 次数] [transpose 半音数] [uid 原轨道ID:原片段ID]`。次数为 1–256，包含首次播放。移调为 −127 至 127 半音。片段不能超过工程末尾，移调后音高必须仍在 MIDI 范围内。 |
| 离线插件状态 | 顶层 `plugin_state instance plugin version component [controller]` 保留[不透明状态引用](plugin-history.zh.md)。工程包保存相应的二进制数据。Audio Unit 使用 `auv2_<CID>` 或 `auv3_<CID>`，状态版本为 1，只包含组件数据流。此操作不会运行插件。 |
| 素材引用 | 在工程顶层声明 `media id "path" [duration_seconds]` 或 `media id "path" frames count sample_rate`。 |
| 离线设备 | `plugin_device instance track slot format class_id fingerprint on` 在插入位上放置[设备](plugin-history.zh.md)。格式选择 `vst2`（非零唯一 ID，8 个十六进制字符）、`vst3`（32 个十六进制字符）或 `clap`（区分大小写的描述符 ID，用双引号括起）。在 macOS arm64 上还可以添加 `auv2` 或 `auv3`。类 ID 按类型、子类型、厂商的顺序拼接，每段为 8 位非零十六进制数。输入不区分大小写，统一规范为大写。Windows 离线保留已有的 Audio Unit。指纹填 `-` 表示不固定模块，将 `on` 换为 `bypass` 可旁通设备。声明正上方的 `// velto-plugin` 注释可携带显示名称、厂商和用途。Velto 在实例、格式、类和指纹均匹配时才显示该名称。加载仍按原设备身份进行。 |
| 共享乐器 | `instrument_part id instance track midi_channel output "name" [mixer_insert]` 将线性 MIDI 轨道关联到首个插入位的乐器。OUT 1 使用设备轨道。所有声部轨道（包括设备轨道）都不能含有媒体片段或冻结片段。每个编号大于 1 的输出都需要一条从设备轨道到对应声部轨道的发送，来源为该乐器的辅助总线 `output - 1`，ID 为 `part_<part_id>`。同一总线到该声部轨道只能有这一条发送。 |
| 媒体片段 | 在轨道内写 `media_clip id bar:beat media_id offset_seconds duration_seconds [uid origin_track:origin_clip] [options]`。可先引用后声明素材。 |
| 文件尾 | 至少有一条轨道。最后一条命令为 `finish`。 |

方括号表示可选参数。片段的 `repeat` 和 `transpose` 顺序任选，各自最多写一次。轨道 ID 和音型 ID 各自在工程内唯一，片段 ID 在所属轨道内唯一。可以先写轨道，后定义它引用的音型。

**小节编号和小节内的拍位从 1 起算，自动化点与接口的拍数偏移量从 0 起算。** 文件里的 `小节:拍` 从 `1:1` 开始，支持 `1:2.5` 这样的分数拍。`note` 相对音型起点，`clip` 相对工程起点。4/4 拍中，每小节的拍位必须大于等于 1 且小于 5。第 2 小节开头的 `2:1` 对应 `seek` 的 `{"beat":4}`。在解析结果中，`clip.start` 从工程起点计算拍数，`note.start` 从片段起点计算拍数，包含重复播放产生的偏移。每拍的单位由拍号分母决定，`tempo` 始终按每分钟四分音符数计算。120 BPM、6/8 拍时，一拍为 0.25 秒。

## 三种入口如何调用同一操作

在 4/4 拍工程中跳到第二小节开头，三种入口最终都向引擎发送 `{"op":"seek","beat":4}`。

| 入口 | 调用方式 |
| --- | --- |
| GUI | 打开**操作**面板，选择 `seek`，参数填 `{"beat":4}`，点击**执行**。面板从后端 `describe` 取得全部操作。 |
| CLI | `'{"beat":4}' \| & $velto seek -` |
| MCP | 调用 `tools/call`，`params` 为 `{"name":"seek","arguments":{"beat":4}}`。 |

CLI 语法为 `velto-cli [--port N] <operation> [JSON|-]`。无参数时默认传 `{}`。用 `-` 从标准输入读取 UTF-8 编码的 JSON 对象。用这种方式传入多行源码可避开 PowerShell 处理命令行引号时的差异。各客户端会将操作名填入 `op`，参数对象中只需包含操作的参数。

需要共用一条连接时，请运行 `velto-cli [--port N] session`。每行发送一条包含 `op` 的完整 JSON 对象，每行会收到一条响应。关闭标准输入即可释放连接。

### 操作清单

通过 `describe` 的 `result.tools` 查看当前操作目录、英文说明和 JSON 模式。下表涵盖直连和受管会话。`bind_session`、`list_participants`、`set_participant` 和 `follow_selection` 仅适用于受管会话。通过 CLI 或 MCP 桥路由时每次请求都要带 `session_id`。直接连接该引擎的套接字只在绑定时传入。普通参与者快照不包含设置、设备和私有工程包详情。`?` 表示可选参数。

| 操作 | 参数 | 成功时的 `result` 或效果 |
| --- | --- | --- |
| `describe` | 无 | `version` 和 `tools` |
| `get_context` | `fields?, window?, selection?` | 读取指定窗口或显式选区的不可变快照。 |
| `query` | `entity, filter?, fields?, offset?, limit?` | 按页查询轨道、素材引用、片段、已放置的音型、资源、音符、节点、参数、自动化点或已公开的动作。 |
| `list_resources` | `filter?, offset?, limit?` | 列出工程资源、当前使用数、引用位置、内容版本和保护状态。 |
| `reuse_resource` | `revision, id, version?, track?, start?, instance?` | 恢复素材引用或曲线源，放置片段或曲线实例，或恢复离线插件占位实例。操作可一步撤销。 |
| `protect_resource` | `revision, id, protected` | 设置或取消持久保护，不改变撤销栈和重做栈。 |
| `preview_purge_unused_data` | `revision, recursive?, include_history?` | 查看闲置资源 ID、依赖、恢复引用、可能丢失的历史和可回收字节数。两个选项默认为 false。 |
| `purge_unused_data` | `revision, preview_id, confirm_history?` | 仅执行最后一次预览。删除历史须另行确认。不可撤销。 |
| `list_capabilities` | 无 | 查看权限、条件键、事件主题和数量限制。 |
| `list_actions` | `origin?` | 列出注册的动作和参数结构。 |
| `describe_action` | `id, origin?` | 按 ID 查看动作。 |
| `execute_action` | `id, arguments?, revision?, selection?, preview?, window?, input?, ui?, origin?` | 调用内置命令、宏或受信脚本。脚本返回任务编号。设置 `preview: true` 可在保存前查看拟议编辑。 |
| `get_actions_status` | `job?, origin?` | 读取近期任务、结果、错误和日志。 |
| `cancel_action` | `job, origin?` | 取消尚未完成的任务并放弃暂存编辑。 |
| `get_changes` | `since?, topics?, subscription?, limit?` | [读取游标后的事件](events.zh.md)或轮询订阅。历史被截断时用 `get` 刷新。 |
| `subscribe_events` | `topics?, exclude_origin?, min_interval_ms?` | 订阅事件，可按主题、来源和最短间隔筛选。 |
| `unsubscribe_events` | `subscription` | 取消订阅。 |
| `get` | 无 | 读取当前视图的 `revision`、事件游标 `cursor`、`document` 和 `status`。受管视图包含 `draft`。直连会话还返回 `midi_ports`、`settings`、`settings_file` 和 `settings_error`。 |
| `get_settings` | 无 | 读取本机配置 `settings`、`settings_version`、实际路径 `settings_file` 和诊断 `settings_error` |
| `get_keymaps` | `id?, preset?, binding?, command?, key?, keep_switches?, flatten?` | 列出、校验、预览或导出[键鼠预设](keymaps.zh.md) |
| `set_keymap` | `settings_version, change` | 保存、克隆、重命名键鼠预设，切换时可指定 `scope`。用 `replace` 或 `replace_mouse` 分别替换绑定，用 `reset` 还原本地修改 |
| `list_plugins` | Windows x64 可选 `include_preview` | 读取[文件查找](plugin-discovery.zh.md)和 [Audio Unit 注册](audio-units.zh.md)结果。经验证的桌面还会收到 `search_paths`、`paths_version`、`can_discover` 和 `audio_unit_registry`。在 Windows x64 上，经验证的桌面还会收到 `check_on_startup`。 |
| `set_plugin_paths` | `paths_version, paths, reset?, discover?, check_on_startup?` | 仅限经验证的桌面。以 `{format,path,enabled}` 条目替换列表。目录不适用于 Audio Unit。传入 `[]` 禁用所有目录，传入 `[]` 并设置 `reset: true` 恢复默认目录。用 `discover: true` 在保存后立即查找。在 Windows x64 上，省略 `check_on_startup` 可保留当前偏好。 |
| `discover_plugins` | 可选 `paths_version`、`startup` | 刷新 Windows x64 或 macOS arm64 上 VST2、VST3 和 CLAP 文件的元数据和缓存结果。macOS arm64 默认还会读取 AUv2 和 AUv3 的注册元数据。启动时指定 `--vst2-dir`、`--vst3-dir` 或 `--clap-dir` 中任一项后，只查找文件形式的插件。经验证的桌面端可直接查找默认目录，也可传入 `paths_version`，在查找前拒绝已变更的设置。其他客户端查找默认目录须取得本机批准，且必须省略 `paths_version`，否则返回 `forbidden`。仅经验证的 Windows x64 桌面端可发送 `startup: true` 以恢复列表并应用启动偏好，此时必须附带 `paths_version`。 |
| `scan_plugin` | `id, fingerprint` | 在原生子进程中扫描一个模块。Audio Unit 的指纹只涵盖注册元数据。即使 `module_info` 已列出处理器类，仍须成功扫描才能启动。VST2 扫描会创建并关闭一个插件实例。经验证的桌面免去 Velto 确认框，其他 GUI 和 CLI 请求需本机确认，MCP 和普通客户端会收到 `denied` |
| `list_plugin_devices` | 无 | 列出已放置的离线设备、未放置的快照和保留的预设。 |
| `list_plugin_editors` | 无 | 读取工程标识 `project_id`、修订号 `revision`、宿主忙碌状态 `busy` 和[各实例的编辑器状态](plugin-host.zh.md)，无需加载插件或列出预设。 |
| `list_plugin_hosts` | 无 | 查看[插件工作进程](plugin-host.zh.md)，在 macOS arm64 上也包括 AUv2 和 AUv3。核对各格式的可用性、`format_diagnostics`、启动状态、以帧计的延迟和 `error_kind`。若能取得某一代工作进程失败的原始原因，`failed[].error` 会给出该原因。每个实例的 `state_history` 表示[手势历史支持情况](plugin-history.zh.md)，另有 `can_save_state` 和 `state_version`。 |
| `control_plugin_host` | `revision`、`instance`、`action` | 仅限本机 GUI 或 CLI。用 `start` 启动（可选 `isolated: true`）、`stop` 停止（可选 `generation` 核对代次），或用 `restart` 加上故障代次 `generation` 重新启动。若 `stop` 在等待进程退出时返回 `busy`，请轮询 `list_plugin_hosts`，直到该代次从 `stopping` 中消失。只有经验证的桌面可免去启动时的本机确认。若运行中的实例报告 `can_save_state: true`，可用 `save_state` 并传入当前 `generation`。新增或更改快照只记一步撤销。 |
| `control_plugin_editor` | `revision, instance, generation, action` | 仅限本机 GUI 或 CLI。对已运行宿主的[原生窗口](plugin-history.zh.md)请求 `open`、`focus` 或 `close`。查看 `editor_supported` 确认是否支持 VST2、VST3 或[嵌入式 CLAP Win32 视图](plugin-host.zh.md)。在 Windows 上，经验证的桌面端打开编辑器时不弹出 Velto 确认框。在 macOS 上，每次打开 CLAP 或 VST2 编辑器都要单独确认，VST3 编辑器不可用。启用 VST3 的 `enable_auto_save` 仍需本机确认。仅在 `can_auto_save: true` 时可启用。失焦或从 Velto 关闭时检测到的变化合为一步撤销。用 `disable_auto_save` 取消请求或关闭自动保存。 |
| `edit_plugin_device` | `revision, action, instance?, new_instance?, track?, position?, format?, class_id?, fingerprint?, bypassed?, preset?` | [添加、放置、移动、复制、替换、删除、旁通设备或调用预设](plugin-history.zh.md)。只有 macOS arm64 能新建 Audio Unit 实例或占位设备。对旧工程可传入 `action: "annotate"` 和 `instance` 补全显示注释。目录中须有与固定指纹匹配且无歧义的条目。重复提交相同注释不会改写文本。每个事务仅包含一项设备编辑。 |
| `set_instrument_parts` | `revision, instance, parts` | 替换一个共享乐器的声部映射及返回发送。传入空列表解除全部声部关联。 |
| `list_audio_devices` | 无 | 列出设备 ID、默认采样率和支持的格式。在直连会话中，获准的 CLI 和 MCP 请求看到的是缓存的 ASIO 条目。 |
| `configure_audio` | `settings` | 替换本地偏好 `settings.audio`。更改会停止活动的流 |
| `set_audio_input` | `armed, input?, track?, monitor?` | 为音轨准备所选输入、更改监听或解除准备 |
| `audio_recording` | `action, project_id?, revision?, input?, track?, beat?, count_in_beats?, punch?, take_id?` | [可设置预备拍和切入范围的录音](devices.zh.md)。停止并保存时添加一条媒体引用和一个片段，可一次撤销。 |
| `set_settings` | `language?, desktop?, backups?, settings_version?` | 设置语言（`"en"` 或 `"zh"`）、桌面偏好或备份策略。替换 `desktop` 时，若当前或待写入的对象包含 `keymaps`，就必须传入 `settings_version`。返回与 `get_settings` 相同的字段。 |
| `collect_project` | `revision, path, media_mode?, preview_id?` | 预览包含直接复制或软链接素材的文件夹，用预览 ID 确认生成。 |
| `pack_project` | `revision, path, media_mode?, preview_id?` | 预览新建 `.veltopack`。私有桌面复制外部素材时可能先收到 `package_access`。逐项核对后用该令牌换取实际预览，再以相同输入确认预览。 |
| `draft_status` | — | 仅限受管会话。直接在 `result` 中读取 `workspace`、`can_save`、`behind`、`base_revision`、`shared_revision`、`revision` 和 `dirty`。另请核对 `actor_id`、`can_discard_own`、`can_submit`、`can_tag`、`can_restore` 以及可能返回的 `isolated` 标记。 |
| `shared_snapshot` | — | 仅限受管会话。读取已提交的 `document` 及其共享版本号 `revision`。 |
| `sync_workspace` | `revision, preview` | 预演或将最新保存版本合入草稿。返回 `revision`、`diff` 和 `changed`。 |
| `keep_draft` | `revision` | 仅限受管会话。在本机保留工作区草稿，不发布。 |
| `discard_draft` | `revision, only_mine?` | 仅限受管会话。丢弃工作区待保存的修改并重新载入已保存版本。设置 `only_mine` 可防止丢弃其他编辑者的修改。 |
| `submit_draft` | `revision, title` | 仅限受管会话。提交一份固定的文本差异供审核，取得 `proposal_id`。 |
| `update_draft_proposal` | `revision, proposal_id, version, title` | 用当前草稿更新自己的待审提案，形成新版本。 |
| `withdraw_draft_proposal` | `revision, proposal_id, version` | 撤回自己指定版本的待审草稿提案。 |
| `resolve_workspace_recovery` | `revision, id, action` | 仅限经验证的受管桌面端。使用当前的 `package.recovery.id`，允许恢复时可选 `restore`，或选 `discard` 备份工作区并打开已保存的版本。 |
| `save_package` | `revision, message?` | 核验原工程包并写入获准保存的工作区修改。有改动时保存会生成 Git 提交。`message` 为字符串。 |
| `relink_media_link` | `revision, path, source` | 将托管链接修复为已授权的同内容原件。 |
| `bind_session` | `session_id, actor, credential?, workspace?` | 以新查看者身份加入或用 Actor 凭据认证。每条连接可选择 `"shared"` 或 `"independent"`。详见[协作](collaboration.zh.md)。 |
| `list_participants` | — | 读取在线参与者及授权范围。 |
| `set_participant` | `actor_id, role, tracks?, capabilities?` | 替换授权或撤权。贡献者至少要指定一条轨道。编辑者须显式获授 `save` 才能直接发布。空能力列表会移除全部能力。 |
| `follow_selection` | `follow, client_id?` | 跟随指定的在线客户端，省略目标时跟随桌面，也可恢复独立选区。 |
| `merge_transaction` | `revision, edits, preview?, base?` | 预演取得依赖令牌。提交时沿用原编辑、原修订和令牌。 |
| `propose_transaction` | `revision, edits, title` | 保存提案与差异，工程保持不变。 |
| `list_proposals` | — | 对 `kind: "draft"` 的提案，请读取 `version`、`diff`、`shared_revision`、`stale`、`can_accept` 和 `can_reject`。`edits` 列表为空。`versions` 数组列出你有权查看的提案版本。 |
| `resolve_proposal` | `revision, proposal_id, accept, version?` | 使用审核者的工作区修订号。传入审阅过的提案 `version`（64 位无符号整数，草稿提案更新后必填）。接受时会复核双方授权、已保存版本、原文和差异。拒绝不会更改工程包。 |
| `list_changes` | — | 查看作者、事务、受影响对象、依赖关系及阻止撤销的原因。 |
| `undo_change` | `revision, transaction_id?, actor?` | 撤销 `list_changes` 中一项符合条件的修改。`undone` 返回被撤销的事务 ID，`history` 描述原编辑。 |
| `list_transactions` | — | 返回 `revision` 和 `transactions`。每行包含数字 `id`、`actor_id`、`name` 和布尔值 `applied`。 |
| `list_commits` | — | 返回 `commits`，每行包含字符串 `id`、`message`、`author`、`committer` 和标签名数组 `tags`。 |
| `revert_transaction` | `revision, transaction_id, preview, resolutions?` | 用数字 ID 指定工作区事务，预演或应用撤回。 |
| `revert_commit` | `revision, commit, preview, resolutions?` | 用字符串 ID 指定已保存的 Git 提交，预演或应用撤回。两种撤回操作都返回 `revision`、`diff`、`conflicts` 和 `changed`。 |
| `set_snapshot_tag` | `name, commit` | 用提交 ID 设置具名备份标签。传入 `commit: null` 可删除标签。 |
| `restore_snapshot` | `revision, commit, preview` | 用 Git 提交 ID 预演或恢复该版本的快照。 |
| `realtime_status` | — | 查看设备占用及阻止休眠的原因。 |
| `set_realtime_mode` | `mode` | 选择 `foreground`、`background`、`realtime` 或 `sleeping`。 |
| `list_backups` | 无 | 按从新到旧的顺序列出本机各工程的快照。`backups` 中每项包含 `id`、`file`、`project_id`、`id_persisted`、`revision` 和 `created_ms`（Unix 毫秒时间戳） |
| `recover_backup` | `revision, id, path` | 校验后写出具有新工程 ID 的副本，返回当前版本号和目标路径。当前会话与历史保持不变 |
| `persist_project_id` | `revision` | 将当前临时 ID 写入文件头，已有 ID 保持不变 |
| `save_template` | `revision, id` | 用新模板名保存源码。含有在用或保留素材时，请改用 `pack_project`。 |
| `list_templates` | 无 | 在 `templates` 中返回排好序的模板 ID 数组 |
| `new_from_template` | `revision, id, path` | 新建 `.veltopack`，返回绝对路径，当前会话保持不变。 |
| `source` | 无 | 读取 `source`、`revision` 和 `error`，适合编辑前获取原文 |
| `status` | 无 | `revision` 和 `status` |
| `sync` | `since?, view?, cursor?, catalog?` | 返回你在 `get` 中可见的字段。`since` 与你的视图版本号相同时，`document` 为 `null`，受管视图仍包含 `draft`。直连会话仍返回 `media_generation`、`backup_error` 和 `settings_version`。传入桌面端的 `view` 时还会返回 `automation`。省略 `since` 或传入不同的版本号可获取完整文档。 |
| `validate` | `source` | 校验文本，成功返回 `valid: true`、轨道数 `tracks` 和小节数 `bars`，不写盘 |
| `source_language` | `method, source?, version?, offset?` | 只读分析草稿。用 `initialize` 查询限制和方法，其余方法都要提供全文和客户端版本号。 |
| `apply` | `revision, source` | 校验完整源码并更新工作副本。可用于修复首次加载时解析失败的文件。 |
| `replace` | `revision, from, to` | 按字面替换一处文本。`from` 必须非空且恰好出现一次 |
| `set_tempo` | `revision, tempo` | 将初始速度设为 20 至 400 BPM 范围内的值。 |
| `edit_time_map` | `revision, initial_meter?, changes?` | 替换初始拍号或编辑速度点与拍号变化，整批可一次撤销 |
| `convert_time` | `beat?, seconds?, frame?, bar?, beat_in_bar?, sample_rate?, clip?, local_seconds?, source_seconds?, source_frame?` | 换算一个位置，不改变播放头或工程 |
| `set_track` | `revision, track, mute?, solo?, gain?, pan?` | 按轨道 ID 提供至少一个混音参数。`mute` 和 `solo` 用布尔值，`gain` 为 −90 至 +12 dB，`pan` 为 −1 至 1 |
| `set_key_map` | `revision, track, instance?, map` | 替换一条轨道或该轨道上一个乐器实例的琴键映射。可一步撤销。 |
| `edit_track_version` | `revision, track, action, version?, name?` | 创建、复制、切换、重命名或删除[轨道版本](track-versions.zh.md)。仅当前版本提供可编辑的片段。 |
| `edit_parameter_macro` | `revision, change` | 定义[参数宏](parameter-macros.zh.md)。用 `set_parameter` 设置 `macro:<id>` 的基础值。每笔宏事务只能提交一项操作。 |
| `edit_modulation` | `revision, modulation` | 替换[调制图](modulation-vca.zh.md)。读数见 `status.modulation`。 |
| `edit_vca` | `revision, action, id, name?, tracks?, gain_db?, mute?, paused?` | 管理 VCA 组。在 `vca:<id>:gain` 录制增益点。 |
| `reset_levels` | `project, track?` | 按稳定轨道 ID 重置[保持读数](level-meters.zh.md)，省略 `track` 则重置主输出。在受管会话中需要全局传输权限，不计入撤销历史。 |
| `set_midi_chain` | `revision, track, processors` | 替换最多 16 个 MIDI 处理器。空数组清空处理链，保留原音符和录音。 |
| `retrospective_midi` | `action, project_id?, revision?, track?, clip_uid?` | [回溯 MIDI](retrospective-midi.zh.md) 仅限直连。`status` 和 `clear` 不带其他字段。`recover` 需要工程 ID、修订号和轨道。`prepend` 还需要同一连接找回的片段 UID。每次编辑可一步撤销。 |
| `set_retrospective_midi` | `settings` | 仅限经验证的直连桌面。设置 `enabled`、`buffer_minutes` 和 `pause_seconds`。关闭功能会清空私有输入。 |
| `preview_music_xml` | `revision, path` | 预检不超过 4 MiB 的未压缩 UTF-8 分谱式 MusicXML。四条[乐谱命令](studio.zh.md)都接受本机绝对路径，相对路径以工程目录为起点。 |
| `import_music_xml` | `revision, path, fingerprint` | 使用预检指纹替换整个编排，一次即可撤销。文件变化或历史容量不足都会阻止替换。 |
| `export_music_xml` | `revision, path` | 写入新的 MusicXML 文件，不覆盖已有文件。 |
| `export_score_print` | `revision, path, track?` | 新建 HTML 乐谱。打开和打印文件均须明确选择。 |
| `preview_media_relink` | `revision, directory` | 在已授权的绝对目录中查找[丢失的媒体](batch-relink.zh.md)。私有预览在 120 秒后过期。 |
| `poll_media_relink`, `cancel_media_relink` | `preview_id` | 在发起预览的连接中读取或取消预览。 |
| `apply_media_relink` | `revision, preview_id, choices` | 按从 1 开始的编号选择候选项。省略的 ID 会跳过，共享链接须采用一致的选择。 |
| `separation` | `action` 及对应字段 | 从经验证的桌面明确批准[音源分离](separation.zh.md)，仅导入勾选的分轨。可用 `edit_clip` 的 `muted` 将原片段静音。 |
| `list_plugin_trust`, `revoke_plugin_trust` | 见 `describe` | 在经验证的 Windows x64 桌面上管理[本地信任](plugin-host.zh.md)。受管会话还需全局插件和文件权限。变更不进入工程历史。 |
| `list_chain_presets`, `save_chain_preset`, `preview_chain_preset`, `apply_chain_preset` | 见 `describe` | 追加预设前检查[插入映射](chain-presets.zh.md)。应用确认后的选择只产生一个撤销步骤。启动插件需要另行批准。 |
| `get_parameter` | `address, beat?` | 读取 `revision`、参数描述 `parameter`、`beat` 和 `value`。轨道、媒体片段、VCA 增益和宿主插件自动化接受从 0 开始的拍位置。读取参数宏时省略 `beat`。 |
| `set_parameter` | `revision, address, value, record_at?` | 写入参数查询返回的可写地址。仅轨道增益和声像、VCA 增益及媒体片段增益接受 `record_at`，可录制一个点并保留基础值。 |
| `edit_plugin_parameter` | `revision, address, version, binding_id, change` | 按稳定 ID [编辑模拟曲线点或模块顺序](adapters.zh.md)。从字段的 `edit` 描述中复制 `version` 和 `binding_id`。 |
| `edit_automation` | `revision, address, action, point_id?, beat?, value?, curve?` | 对轨道增益和声像、VCA 增益或媒体片段增益的自动化点执行 `add`、`update` 或 `delete`。 |
| `edit_curves` | `revision, changes` | 同时修改曲线源和实例，整批可一次撤销。 |
| `sample_curve` | `address, beat?, note_id?` | 读取原生单位下的值、取值范围、位置和生效的实例。读取力度时用音符实例 ID，读取单音符的 MIDI 或模拟参数表情时同时提供拍和实例 ID。 |
| `preview_curve_import` | `input, options?, targets?` | 预览 [PNG 轮廓、SVG 路径、数值采样或笔刷](curve-io.zh.md)，生成一批可交给 `edit_curves` 的修改。PNG 需要本地文件路径。 |
| `preview_curve_transform` | `transform` | 对原生单位的点做量化、重采样或阶梯化，检查同拍冲突和误差，不保存。 |
| `export_curve` | `source, format, path?, interval?` | 用曲线源 ID 或直接传入的形状导出文本、新文件或可复用的笔刷。 |
| `edit_track` | `revision, action, track?, name?, color?, sound?, position?, output?, group?` | 新增、修改、复制或删除轨道。位置从 0 起算。用 `@master` 恢复直连主总线。`action: group` 时在 `group` 中提供[轨道组编辑](track-groups.zh.md)。 |
| `edit_routing` | `revision, track, kind, action, id?, target?, tap?, gain_db?, position?, latency_frames?` | 新增、修改或删除发送或插入位。每项修改都可以在事务中预览，也可以撤销。 |
| `edit_network` | `revision, network` | 创建、整体替换或移除一个[模块网络](mixer-network.zh.md)，撤销一次即可还原。编辑不会启动或重新加载插件。 |
| `edit_media` | `revision, action, id, path?, duration_seconds?, frames?, sample_rate?, placement?` | 新增、重链或删除无引用的素材。直接导入外部文件时，`placement` 可指定 `track` 和从零开始的起始拍 `start`。 |
| `check_media` | `revision, id?` | 检查单个或全部引用的文件元数据。返回 `revision` 以及包含 `id` 和 `state` 的 `items`。 |
| `prepare_media` | `revision, id, action, path?, fingerprint?` | 为本次会话加载或卸载一份只读素材。加载时需传入当前素材的准确路径并具备读取权限。返回 `revision`、`id`、`prepared`，加载成功还会返回 `frames`、`sample_rate` 和 `fingerprint`。 |
| `read_media_peaks` | `revision, clip_uid, start, end, columns, offset?, limit?, media_generation?` | 按工程拍位读取媒体片段的一页素材峰值，保留正负号。仅读取本次会话已准备的副本。 |
| `consolidate` | `revision, clips, start, end, path, sample_rate?` | 按所选媒体片段的 UID 排队生成一个 WAV 文件。`jobs` 返回一个任务 ID。在 `status.exports[].consolidation` 中查看替换结果。 |
| `freeze_track` | `revision, track, sample_rate?, request_plugin_hosts?` | 将当前片段冻结到已打开的工程包。仅本机直连 GUI 或 CLI 可请求[单独批准宿主](hosted-freeze.zh.md)。`jobs` 返回一个任务 ID。 |
| `thaw_track` | `revision, track` | 一步恢复原片段实例，可撤销。保留 WAV 文件和媒体资源。 |
| `edit_clip` | `revision, action, track, clip?, start?, end?, at?, length?, bars?, target_track?, transpose?, media_id?, offset_seconds?, duration_seconds?, offset_frames?, duration_frames?, gain_db?, fade_in_seconds?, fade_out_seconds?, fade_in_shape?, fade_out_shape?, reverse?, muted?, envelope?, pitch_semitones?, stretch_ratio?, warp?, warp_edit?, other_clip?, shape?` | 新增、修改、复制、删除、裁剪或切分片段。媒体片段支持滑移和交叉淡化。通过 `target_track` 跨轨移动或复制。MIDI 片段以半音为单位移调。 |
| `edit_note` | `revision, action, track, clip, note_id?, note_ids?, index?, indices?, scope?, start?, midi?, length?, velocity?, grid?, range?` | 在片段实例或共享音型中新增、修改、复制、删除或量化音符。切分所选音符实例。 |
| `preview_transaction` | `revision, edits` | 校验整批修改，返回拟写入的 `source` 和 `project`，不保存 |
| `transaction` | `revision, edits, name?` | 整批应用为一个可撤销的步骤。可用字符串 `name` 为历史中的这一步命名。 |
| `undo`、`redo` | `revision, transaction_id?` | 撤销或重做一步。除经验证的桌面端外，受管客户端必须指定对应的 `status.undo_id` 或 `status.redo_id`。返回 `revision`、`status` 和 `history`。 |
| `select` | `track, clip?` | 按 ID 选择轨道，也可同时选中该轨道上的片段。省略 `clip` 会清空片段选区 |
| `play`、`pause`、`stop` | 无 | `play` 从当前位置开始，位于工程末尾时从头开始。`pause` 冻结播放头和编排，已触发的音符继续到时值结束，再自然释放。续播不会重触发这些音符。`stop` 终止声音并回到开头。 |
| `stop_sounds` | `track?` | 立即消除所有轨道或指定轨道的当前声音，保留走带状态、位置和后续起音。省略 `track` 表示全部。未知 ID 或 null 会被拒绝。受管会话中，两种范围都需要全局走带权限。命令队列已满时返回 `busy`。脚本使用 `transport.write` 和 `ctx.actions.stop_sounds()` 或 `ctx.actions.stop_sounds("track3")`。 |
| `seek` | `beat` | 移动到从工程起点算起的绝对拍位。范围从 0 到工程总拍数，含两端，支持分数拍 |
| `loop` | `enabled` | 开关当前区间的循环播放。默认区间覆盖整份工程 |
| `set_transport` | `metronome?, loop_start?, loop_end?, master_gain?` | 至少提供一项。开关节拍器，以拍为单位设置循环边界，或调整主总线增益（−90 至 +12 dB）。`loop_end` 设为 0 时，循环终点跟随工程末尾 |
| `export_wav` | `path` | 将 48 kHz 整曲混音加入队列 |
| `queue_exports` | `revision, outputs, start?, end?, sample_rate?, format?, bit_depth?, loudness?, realtime?, realtime_input?, priority?, request_plugin_hosts?, tail_frames?` | 将对齐的[立体声文件](export-formats.zh.md)加入队列。返回的 `jobs` 按请求顺序列出任务 ID |
| `cancel_export` | `job` | 在后台线程开始写入最终文件前取消一个排队中或正在运行的任务 |
| `retry_export` | `job, path?, priority?` | 重试失败或已取消的混音或分轨导出，沿用原 ID、快照和范围。合并片段或冻结轨道需要重新提交。 |
| `import_midi` | `revision, path` | 用 MIDI 音符、控制事件和时间图替换编排，可通过一次撤销恢复 |
| `import_midi_controls` | `revision, path, track, beat?, from_beat?, channel?` | 在已有轨道上添加控制曲线，保留音符和时间图，一次即可撤销 |
| `export_midi` | `path` | 将所有轨道写入新的标准 MIDI 文件 |
| `midi_input` | `action, source, window?, trigger_id?, target?, targets?, channel?, note?, notes?, velocity?, controller?, value?, release_value?, program?, time_us?` | 在当前连接上发送实时音符和控制消息，必填字段取决于操作类型 |
| `midi_recording` | `action, project_id?, revision?, targets?, input_port?, beat?, count_in_beats?, follow_transport?, loop_range?, overlap?, take_id?, time_us?, events?` | 独立[录制 MIDI](midi-recording.zh.md)，或跟随播放和循环。停止录制或提交时一次保存，撤销一步即可还原。 |
| `list_midi_ports` | — | 刷新调用方可访问的 [MIDI 端口](midi-ports.zh.md)和路由。其他客户端只能看到启动时明确共享的端口。 |
| `connect_midi_port` | `port, targets?, automatic?` | 连接端口。输入目标省略或为 `[]` 时仅监看。只有经验证的桌面可使用 `automatic`，在复核条件后自动连接。 |
| `remember_midi_input` | `port, targets, reconnect` | 经验证的桌面保存名称唯一的输入端口和路由。将 `reconnect` 设为 `false` 可保留路由并关闭自动重连。 |
| `disconnect_midi_port` | `port` | 释放保持中的消息，关闭端口并移除指向该输出的路由。 |
| `read_midi_events` | `since, limit?` | 读取路由前的输入事件，最多 256 条。从 `cursor` 继续，或从 `head` 开始只接收新输入。用 `streams` 核对当前连接。每个流独立计时，单位为微秒。 |

当 `get`、`sync`、`get_settings` 或 `set_settings` 的返回值包含设置时，`result.settings.language` 给出当前语言。设置文件加载成功时 `result.settings_error` 为 `null`。

工程编辑、选择和播放控制会在 `result.status` 中返回会话状态。查看 `beat`、`playing`、`looping`、`loop_start`、`loop_end`、`metronome` 和 `master_gain` 了解播放控制状态。`track` 和 `clip` 表示当前选择。遇到播放问题时查看 `audio_error`。用 `can_undo` 和 `can_redo` 判断是否有可撤销或重做的工程操作。`undo_id` 和 `redo_id` 分别表示当前工作区下一步可撤销或重做的事务 ID，栈为空时对应值为 `null`。`peaks` 表示主总线的左右声道电平，`track_peaks` 按工程中的轨道顺序列出各轨左右声道电平。`document` 含文件路径 `file`、版本 `revision`、文本 `source`、最近一次有效的解析结果 `project` 和诊断 `error`。

启用动作前，请先审查代码和清单。若清单中没有 Rust 动作，可向启动脚本传入 `-Actions <manifest>`，或向引擎传入 `--actions <manifest>`。只要包含 Rust 动作，就须先计算已审阅的整份清单的 SHA-256 摘要，再直接启动本机引擎并传入 `--actions <manifest> --approve-rust-extensions <manifest_sha256>`。原生库在引擎进程内运行。每次调用 `process` 扩展时，引擎都会启动独立程序。两者都拥有你的账号对文件和网络的访问权限。`describe` 的 `extensions` 列出允许 MCP 使用的扩展。桌面端通过 `sync.view` 发布各窗口的焦点和选区，`cursor` 与 `catalog` 用于获取增量。MCP 桥接程序固定来源为 `mcp`，禁止提交桌面快照。完整流程和限制见[脚本与自动化](automation.zh.md)。

### 检查源码草稿

在**工程源码 → 原始源码**中，将指针悬停在高亮文本上，可查看语法提示或引用对象的声明行。未选中文字时，将光标放在尚未输完的命令或 ID 后，选择**补全**。接受建议只修改草稿。点击第一条诊断可选中对应行。草稿超过 256 KiB 时会暂停实时分析，可用**校验**检查文本。

只读操作 `source_language` 分析调用方提交的快照。托管会话中只有读取权限的参与者也能调用。它不接受路径，不打开引用的文件，不保留缓冲区，也不改变工作副本、修订号、播放状态、选区或撤销历史。内置动作 `velto.source_language` 标明权限为 `project.read`，撤销方式为 `undo: "none"`。

- 只发送 `{"method":"initialize"}` 即可查询 `protocol`（1）、`sync`（`full`）、`methods`、`offset_encoding`（`utf-8`）、`line_base`（1）、`max_bytes`（4 MiB）和 `max_line_bytes`（16 KiB）。
- 其余方法每次都要发送完整的 `source` 和客户端指定的 64 位无符号整数 `version`。响应会原样返回 `version`，若与当前草稿不符，请丢弃该响应。草稿版本独立于工程修订号 `revision`。`open`、`change` 和 `diagnostics` 返回的 `diagnostics` 数组为空，或仅包含第一条解析错误，字段为 `line`、`start`、`end` 和 `message`。
- 调用 `completion` 和 `hover` 时必须提供 `offset`，其余方法请省略此字段。从 0 起按 UTF-8 字节计数，计入 BOM（如有）和原始换行符，偏移量须落在字符边界上。所有范围都含 `start`、不含 `end`。行号从 1 开始。缺少草稿或版本号、偏移量无效或草稿超过 4 MiB 会返回 `invalid`。
- `completion` 返回的 `items` 各项包含 `start`、`end` 和替换文本 `text`。`hover` 返回的 `hover` 对象包含 `start`、`end`、`signature` 和可为 `null` 的 `declaration_line`。无匹配时，补全列表为空或 `hover` 为 `null`。

在直连会话中试试以下命令。第二次调用会建议用 `bars` 替换字节区间 [8, 11) 中的文本。通过 MCP 发送同一请求的方法见[脚本与自动化](automation.zh.md)。

```powershell
'{"method":"initialize"}' | & $velto source_language -
'{"method":"completion","source":"velto 1\nbar","version":7,"offset":11}' | & $velto source_language -
```

### 工程身份

通过 `get_context` 读取 `project.id` 和 `project.id_persisted`，也可以在 `get` 返回的 `document.project` 下读取这两个字段。`document.file` 是二进制工程包路径。如果文件头写有 ID，例如 `velto 1 id demo_42`，重命名、移动文件或重启引擎后 ID 仍然不变。替换整份源码时请保留文件头。在打开的工程包内，Velto 会拒绝改变工程身份的修改。

如果文件头只有 `velto 1`，引擎会分配临时 ID。首次成功**保存**时，当前 ID 会写入工程包，不增加撤销步骤。撤销和重做仍然作用于编辑内容，已保存的工程身份保持不变。在此之前重新打开工程包，可能获得另一个 ID。客户端也可以用当前修订号显式调用 `persist_project_id`。保存 ID 前仍可撤销这次文件头编辑。

`open_session` (`create: true`)、`new_from_template`、`collect_project` 和 `pack_project` 都会写入新的工程 ID。副本会保留原有的轨道 ID、素材 ID、片段 UID 和音符 ID。保存素材引用时记录 `(project.id, media.id)`，保存片段实例引用时记录 `(project.id, clip.uid)`。重新链接会改变素材路径，两种身份均保持不变。删除引用、撤销编辑、清空历史或淘汰旧版本都会保留原文件。在 Velto 外部复制文件会保留文本中已有的 ID。ID 不会授予权限。


### 工程资源

打开**视图 → 资源管理器**，即可[查找引用、复用资源和预览清理范围](studio.zh.md)。对应的桌面动作是 `velto.resources`，默认未绑定快捷键。

使用 `{"filter":{"unused":true}}` 调用 `list_resources`，查找当前使用数为零的资源。响应包含 `project_id`、`revision`、`resources`、`offset` 和 `total`。默认每页最多 100 条，`limit` 可设为 1 至 500。要选取部分字段，请调用 `query`，指定 `entity: "resources"` 并读取 `items`。

- 每条记录包含 `id`、`name`、`kind`、选用的 `version`、保留的 `versions`、逻辑大小 `size_bytes`、`users`、`references`、`in_source`、`unused` 和 `protected`。每个片段实例计一次，带重复播放的片段也只计一次。引用位置包含实例 ID 和从 1 起算的源码行号。片段引用还包含轨道、轨道内的片段 ID 和起始拍。历史、备份和保护标记都不计入使用数。不同资源可以共用相同的存储数据。
- 要放置音型，请使用 `{"revision":42,"id":"pattern:riff","track":"keys","start":4}` 调用 `reuse_resource`，将版本号和 ID 换成当前值。引擎会恢复缺失的定义并插入新片段。如果已有定义，其内容必须与指定版本一致。若工程拍号的分子已经改变，Velto 会换算所恢复音型的小节位置，保留原来的起始拍和时长。原版本仍可复用。要复用[插件快照](plugin-history.zh.md)，请传入查询返回的 ID 和新的 `instance`，省略 `track` 和 `start`。插件标识、状态格式版本和数据流都相同的实例共用一份不可变资源。编辑已绑定的实例会选用另一份快照。复用操作不会绑定或加载插件。
- 复用素材或共享曲线时，调用 `reuse_resource`，传入当前 `revision` 和 `media:voice` 或 `curve_source:rise` 这样的 ID，还可指定保留的 `version`。引擎会按原 ID 恢复声明。若正文中已有同一版本，声明保持不变。若要恢复不同的旧版本，请先移除当前版本的全部引用及其声明。即使删除或撤销后，新增素材、曲线源或分离出的副本也要使用新 ID。
- 要在同一步放置素材，请传入 `track`，还可用 `start` 指定工程起始拍。默认值与 `edit_clip` 新增片段时一致。要放置曲线，请传入与 `edit_curves` 的 `add_instance` 相同的 `instance` 对象，其中的源 ID 必须匹配。每个片段 UID 或曲线实例 ID 计一次。调整实例位置或变换不会改变源版本。
- 素材版本记录路径和声明的时间范围。复用包成员时会保留相对路径。素材字节与资源数据块分别计量。快照缺少素材字节，因此模板和备份恢复会拒绝包含在用或保留素材的工程。请使用 `pack_project` 保留这些内容。曲线版本包括长度、控制点、手柄和边界值。
- 用 `audio_recording` 停止并保存录音后，可通过返回的 `resource_id` 和 `resource_version` 查找原始录音。`media_versions` 的每一项都列出版本、`duration_seconds`、`frames` 和以 Hz 为单位的 `sample_rate`，未声明的边界信息为 null。片段引用给出以秒为单位的源偏移量和时长，还会在有帧信息时给出左闭右开的 `source_frames` 范围。用 `{"filter":{"recording":true}}` 可查找当前选中录音版本的素材。重新链接后，仍可通过 `recording_version` 找到并复用原始版本。导入的素材及缺少此标记的旧工程中，`recording_version` 为 null。标记和文件名均不授予更改文件的权限。
- 插件预设按状态声明计数，每条声明算一次引用。已放置的实例会列出轨道、插槽、从零开始的插入位置和旁通状态。未放置的状态也计一次。`list_plugin_devices` 的 `presets` 返回同样的资源条目。用设备或未放置状态的 `preset` 和 `preset_version` 可找到对应快照。脚本在查询或预览清理时查看放置位置、状态格式和数据流详情，除 `project.read` 外还需 `plugins.read`。
- 调用 `protect_resource`，传入当前版本号、资源 ID 和 `protected: true`，即可在资源闲置时继续保护它。用 `false` 取消保护。更改保护标记会推进版本号，保留正文和撤销、重做栈。重复设置相同的值没有影响。如果同一目录下的其他文件共用该工程 ID，Velto 会拒绝解除保护。
- 获得 `project.read` 权限的受信任 Python 动作可以调用 `ctx.list_resources(filter={"unused": True})`。要通过 `ctx.actions.invoke` 调用 `velto.reuse_resource` 或 `velto.protect_resource`，请在单独的非预览动作中执行，并授予 `project.read`、`project.write` 和 `actions.invoke`。引擎会核对调用开始时的版本号。这些操作都不接受资源路径或插件原始字节。

移除最后一个实例、撤销导入或清空历史后仍可使用资源。工程包的 `.velto-resources` 索引记录保留版本和保护标记。使用 `pack_project` 可创建工程 ID 不同、包含保留资源的独立副本。清除引用不会删除外部原件。

### 清理闲置数据

1. 用当前 `revision` 调用 `preview_purge_unused_data`，核对 `candidates` 和 `resources` 中的每项资源。当前使用数为零只是清理条件之一。`reasons` 可能包含 `unused`、`in_use`、`protected`、`history`、`backup` 和 `dependency`。当前在用或受保护的资源始终保留。
2. 对照 `dependencies`、`recursive_dependencies` 和 `shared_dependencies`。单次清理仅选择开始时没有父资源引用的闲置资源。设为 `recursive: true` 后，最后一个父资源被移除时，子资源也可纳入清理。音型和插件状态只依赖内容块，两种模式对它们给出相同的候选项。其他工程也可能使用这些块，因此磁盘上的块始终保留。`reclaimable_bytes` 仅计算正文和清单减少的字节数。
3. 逐项检查 `history` 和 `backups`。已验证的备份保有独立副本，中断的副本会阻止清理对应资源。遇到未知或损坏的依赖、归属不明的资源时，操作会停止。普通清理会保留撤销和重做栈中不同的工程状态。如果清理后相邻状态的原文完全相同，撤销或重做一次就能到达下一处不同的原文。如需考虑删除历史，请设置 `include_history: true` 重新预览。仔细核对 `affected_history`。其中的 `undo:1`、`redo:2` 等条目从下一次撤销或重做开始计数，每项代表一个**完整工程状态**。丢弃该状态也可能导致无法回到这一步的其他编辑结果。
4. 用返回的 `revision` 和 `preview_id` 调用 `purge_unused_data`。如果 `affected_history` 非空，还须传入 `confirm_history: true` 才能丢弃这些状态。操作会从本工程永久移除选中的定义和对应的所有保留版本，保留备份、模板及外部原件。读取 `purged`、`reclaimed_bytes`、`affected_history` 和执行后的 `revision`。未清理任何资源时，版本号保持不变。只有当前会话最后一次预览有效。如遇冲突，请重新预览并核对新结果。

受信任的 Python 动作可以单独调用 `ctx.actions.invoke("velto.preview_purge_unused_data", recursive=True)`，需要 `project.read`、`backups.read` 和 `actions.invoke`。从已完成任务的 `purge` 字段读取结果。核对后，另一次调用可单独执行 `ctx.actions.invoke("velto.purge_unused_data", preview_id=token)`，另需授予 `project.write` 和 `resources.purge`。两次调用都使用各自开始时的版本号，都须在脚本预览之外正常运行。

### 速度渐变与变拍号

在播放控制中点击 **BPM** 旁的拍号。选择**初始拍号**可修改第 1 小节的拍号，选择**从此小节起**则从打开对话框时所在的小节开始变拍。该小节已有的拍号变化会保留原 ID。在工程终点打开时，目标为最后一小节。窗口较窄时，可在**更多控件**中找到拍号。

以 7/8 拍为例，把分子设为 7，分母设为 8。在**节拍分组**中输入 `2+2+3`，标出第 1、3、5 拍。将**重音分组**留空可沿用这些重音，也可输入 `3+2+2`，将重音放在第 1、4、6 拍。每项须为正整数，每个列表的拍数之和都须等于分子。两栏均留空时，只有小节首拍带重音。点击**应用速度与拍号**。分组只影响标尺标记和节拍器重音，不移动音符，也不改变力度。

MIDI 文件使用标准拍号消息保存各处的拍号。重音间隔固定且能用 MIDI 时钟字段表示时，Velto 会写入该间隔，否则每个分母单位对应一次节拍器点击。Velto 的音序器专用消息可在重新导入时还原两个列表。其他编辑器可能丢弃该消息。缺少它时，若每次点击跨越多个整拍且能均分小节，Velto 会据此推断等长分组。

文件头可写作 `meter 7/8 groups 2+2+3 accents 3+2+2`。拍号变化同样支持这两个选项，例如 `meter_point bridge 5 7/8 groups 2+2+3`。编排、钢琴卷帘、内嵌曲线和步进分页都跟随工程小节。片段可以在小节中途开始或结束，编辑音符时仍使用相对片段起点的偏移量。

打开**播放控制 → 速度与拍号**。图中横轴以四分音符计，曲线显示已保存的速度，竖线标出拍号变化和播放头的位置。点击**+ 速度点**，设置目标 BPM、小节和拍位。勾选**线性渐变**可逐渐到达目标速度，留空则在该位置立即切换。点击**+ 拍号变化**选择小节和拍号。点击**应用速度与拍号**提交草稿，整批修改可一次撤销。可编辑的 BPM 和点拍测速仍设置初始速度。第二个 BPM 读数显示播放头处的速度。

在至少有四小节、初始速度为 120 BPM、文件头拍号为 4/4 的工程中，试着加入以下顶层命令。

```text
tempo_point rise 2:1 180 linear
meter_point compound 3 6/8 groups 3+3
tempo_point return 4:1 120 step
```

前四拍从 120 BPM 加速到 180 BPM。第 3 小节从拍偏移量 8 开始，其中六个八分音符相当于三个四分音符。第 4 小节的起点因此对应拍偏移量 14、四分音符偏移量 11，速度在此处切回 120 BPM。渐变时，BPM 随四分音符距离线性变化，跨越不同拍号分母时也遵循同一规则。经过的秒数由变化的拍长积分得到。阶跃变化会保持原速，直到目标拍位才切换。最后一个速度持续到工程末尾。

- **位置。** 拍号变化从第 2 至第 `bars` 小节的首拍生效。速度点必须晚于 `1:1`，最晚可到末小节之后的第 1 拍。两种点共用唯一 ID，合计最多 16,384 个，每个位置每种点最多一个。段落、速度点和片段起点都保留文本中的小节位置。如果修改拍号导致拍位失效或片段超出工程末尾，整次修改会失败。
- **音型。** 可复用音型始终按文件头的拍号分子划分局部小节，音符和重复段的拍数保持不变。每个放置位置的实际拍长由当时生效的拍号分母决定。`edit_clip` 的 `bars` 从片段起点所在小节开始，累加连续几个工程小节的拍数。可用 `length` 精确指定拍数。
- **换算。** 换算工程位置时，调用 `convert_time` 并从 `beat`、`seconds`、`frame`、`bar` 中选一项。仅 `bar` 可搭配 `beat_in_bar`（默认为 1）。拍数、秒数、采样帧和四分音符的偏移量均从 0 开始。响应包含所有位置以及 `revision`、`sample_rate`、`quarter`、`tempo` 和 `meter`。采样率默认为 48000 Hz，可选 1 至 768000 Hz，且工程必须至少有一帧。绝对位置四舍五入到最近的采样帧。整拍和速度点对应的帧反向换算时落在该边界上，包括精确的工程终点。其余帧的秒数等于帧序号除以采样率。负数、非有限值和越界位置均无效。
- **编辑。** 将 `initial_meter` 设为 `{"meter":[7,8],"groups":[2,2,3],"accents":[3,2,2]}` 即可替换文件头的拍号和分组。可以单独提交 `initial_meter` 或 `changes`，也可同时提交两者。`changes` 最多包含 16,384 项修改，各项 ID 不能重复。不提供 `initial_meter` 时，至少要有一项修改。`add` 需要 `bar` 以及 `meter` 或 `tempo`，速度点还接受 `beat_in_bar` 和 `curve`（默认为 `step`）。使用 `update` 时传入 ID 和要修改的字段，使用 `delete` 时只需指定 ID。引擎检查整批修改后的结果，允许同时移动速度点和修改所在小节的拍号。请求失败或文本未改变时不增加撤销记录。
- **分组。** 拍号变化和文件头都接受可选的 `groups` 和 `accents` 数组。更新变化点时，省略的字段保留原值，传入 `[]` 可清空对应列表。可在 `project.time_map.initial_grouping` 和 `project.time_map.meters` 各项中读取保存的列表。`convert_time` 响应包含指定位置的 `groups` 和实际生效的 `accents`。
- **脚本。** 有 `project.read` 权限时，可读取 `ctx.project.time_map`，并用 `ctx.convert_time(bar=3)` 按调用时的工程版本换算。时间换算和事件分页读取每个任务合计最多 64 次。有 `project.write` 权限时，可在事务中调用 `tx.edit("edit_time_map", changes=changes)`。

CLI 和 MCP 使用相同的参数。例如，可以在尚未加入上述命令的四小节工程副本上运行以下命令。

```powershell
$revision = (& $velto get | ConvertFrom-Json).result.revision
@{ revision = $revision; changes = @(
    @{ action = 'add'; id = 'rise'; bar = 2; tempo = 180; curve = 'linear' }
    @{ action = 'add'; id = 'compound'; bar = 3; meter = @(6,8); groups = @(3,3) }
    @{ action = 'add'; id = 'return'; bar = 4; tempo = 120 }
) } | ConvertTo-Json -Depth 5 -Compress | & $velto edit_time_map -
'{"bar":4,"sample_rate":44100}' | & $velto convert_time -
```

### 曲线量化预览

[量化协议](quantize.zh.md)可分别预览时间和原生值的调整，报告同拍冲突，并支持固定网格重采样与阶梯化。这些 Rust 运算使用工程的时间映射，不修改工程。

### 点拍测速

点击播放控制栏的**点拍**可打开**点拍测速**浮窗或将它置于前台，这次点击不计拍。在浮窗内，每个四分音符按一次大号**点拍**按钮。按默认快捷键 **T** 或点击自行添加到工具栏的**点拍测速**动作，都会打开浮窗并立即计一次拍。可在**设置 → 键盘与鼠标 → 键盘与层**中重新绑定 `velto.tap_tempo`。

点两次即可看到估算值。以 500 毫秒的间隔连续点五次，结果为 120 BPM。**重新点拍**可清空估算值。关闭浮窗会丢弃尚未应用的点拍记录。点击**应用**设置初始速度，只有速度改变时才会增加一步工程撤销记录。

CLI 和 MCP 都通过 `execute_action` 调用同一 ID。每次点拍都要指定窗口 ID，并使用同一单调时钟记录输入时间戳。请求、预览、脚本权限和确认步骤见[脚本与自动化](automation.zh.md)。

### 琴键映射

在钢琴卷帘中右键单击琴键，选择**编辑琴键映射…**。选择轨道或已放置的乐器实例，填写名称、颜色或备注，也可以标记**奏法切换键**，让该键在调外仍然可用。MIDI 编号始终为 0 至 127，改名不会改变音符、力度或音高。**恢复该键默认值**移除当前范围内的条目。显示时先查找轨道上的整条覆盖记录，再按插槽顺序查找第一个映射该键的实例。

**载入琴键预设**可选基础鼓组、弦乐奏法或自存预设。也可以粘贴 JSON 并选择**导入 JSON**，或选择**复制 JSON**导出当前草稿。载入和导入会替换当前范围的草稿。点击**应用琴键映射**才会写入工程。具名预设保存在本地 `desktop.piano_key_presets` 中，独立于工程撤销历史。

通过 `query` 查询 `tracks`，读取 `key_maps.track` 或 `key_maps.instances[instance]`。用 `set_key_map` 替换映射时，传入当前修订号和轨道 ID。若要修改该轨道上某个乐器的映射，还须传入实例 ID。每个 MIDI 编号只能出现一次。名称最多 64 个字符，备注最多 512 个字符。颜色用 RGB 三个分量表示，每个分量取 0 至 255。传入 `{"keys":[]}` 可清空所选范围。下面的请求将整张映射写入轨道。

```json
{"op":"set_key_map","revision":42,"track":"keys","map":{"keys":[{"midi":24,"name":"Short","color":[139,191,244],"comment":"Low key","keyswitch":true}]}}
```

在工程文本中，轨道内可写 `key 24 name "Short" color #8BBFF4 comment "Low key" keyswitch`，顶层可写 `instrument_key synth 24 name "Short" keyswitch`。实例映射随实例移动，复制后可独立修改，删除或替换实例会移除原映射。[受信脚本](automation.zh.md)在事务中调用 `tx.set_key_map("keys", mapping, instance="synth")`。读取需要 `project.read`，写入需要 `project.write`。读取实例映射还需 `plugins.read`，写入实例映射还需 `plugins.write`。[适配器](adapters.zh.md)可提供映射数据。

用 `midi_channel` 设置轨道默认通道。乐器声部可为[音符表情](note-expression.zh.md)覆盖该设置。在**曲线 → 共享曲线 → + 目标**中，为音符实例绑定私有共享曲线。调用 `sample_curve` 时提供该实例的 `note_id`。轨道采用自动分配时，`tracks` 查询返回的 `midi_channel` 为 `null`。

### 轨道参数与自动化

选中轨道并打开**混音台**。展开轨道节点即可调节增益和声像、管理效果器或打开**发送与插入**。轨头上仍可控制静音、独奏、乐器和输出。

**打开自动化子轨。** 在 Velto 中右击轨道增益、声像、对应的数值读数或支持自动化的插件参数，选择**创建自动化**。编排区会在所属轨道下显示对应子轨，已打开的子轨会直接定位。打开子轨不会添加控制点，也不改变工程修订号或撤销历史。 也可以在[编排轨道头](studio.zh.md)点击 **+** 选择参数。首次为插件参数创建子轨时，若数值不可用，请打开对应参数页，等数值显示后重试。已有的曲线实例仍可按参数地址打开。

Velto 按工程拍位查找已有实例。未覆盖的范围先在本地预览，首次有效编辑才写入工程。覆盖全曲的子轨上已有增益或声像点时，Velto 会尽量保留原有的点 ID。若修改可用线性或保持插值表示，Velto 会通过 `transaction` 提交 `edit_automation`。若需要贝塞尔曲线等表示方式，Velto 会用 `edit_curves` 创建曲线，保留底层轨道点。

**回到上次调整的参数。** 选择**编辑 → 为上次修改的参数添加自动化**。菜单会显示轨道名、插件名（如有）和参数名。可在设置中为 `velto.automate_last_parameter` 绑定快捷键，默认未绑定。

只有通过本桌面控件成功修改基础值才会更新目标。预览、取消、请求被拒、数值未变、录制自动化和原生编辑器读回均保留原目标。切换工作区或断开连接会清除记录。对于插件，Velto 会先核对当前实例和参数列表，再打开子轨。能查看子轨并不授予修改基础值的权限。

在混音台工具栏核对所选轨道的名称和 ID，再从**自动化**中选择**增益曲线**或**声像曲线**，跳转到**曲线 → 轨道点**。若曲线面板已禁用，请先启用。混音台较窄时，打开 **…** 即可找到这些入口和**添加总线**。

用 `query` 查询 `{"entity":"parameters","filter":{"track":"keys"}}`。每一行都有稳定地址、类型、单位、范围、基础值和写入与自动化能力。`track:keys:gain` 随轨道 ID 绑定，重命名或重排轨道后依然有效。`gain` 用 dB，`pan` 从 −1（左）到 1（右），`mute` 和 `solo` 接受布尔值。多个 `set_parameter` 和 `edit_automation` 可放在一个 `transaction` 中，一次撤销。将当前值写回参数或已有点时，原文、修订号和重做历史均保持不变。

用 `query` 查询 `{"entity":"automation","filter":{"address":"track:keys:gain"}}` 获取按拍排序的点。新增点时指定 `beat` 和 `value`，可省略 `point_id` 让引擎分配。每个地址下的 ID 和拍位置分别唯一。拍位置范围为 0 到工程末尾，含两端。更新时传入 `point_id` 和要改的字段，删除时只需在地址和操作之外提供点 ID。`linear`（默认）从当前点线性过渡到下一点，`hold` 保持当前值。第一个点之前使用基础值，最后一个点之后保持末值。

读取时可调用 `get_parameter` 并传入 `{"address":"track:keys:gain","beat":2}`。录制时在 `set_parameter` 中显式传入 `record_at`，同一拍已有点时更新数值，保留 ID 和曲线类型。播放和音频导出会应用轨道与总线的增益和声像自动化。在共享实例覆盖的区间内，实例优先于轨道点。向该区间写入轨道点不会改变共享曲线源。

### 共享曲线

曲线源按局部拍保存形状。每个实例按工程拍放置这条曲线，并将取值映射到目标。例如，在一个含有 `keys` 轨道且长度至少为八拍的工程中，在 `finish` 前添加以下各行。

```text
curve_source rise 2
curve_point rise a 0 0 linear
curve_point rise b 2 1 linear
curve_instance mod rise 2 6 midi:keys:1:cc:1 m1 20 110
curve_instance expr rise 2 6 midi:keys:1:cc:11 m2 45 125
curve_instance wet rise 2 6 mock:keys:reverb m3 30 10
```

对已放置的 [VST2、VST3 或 CLAP 设备](plugin-host.zh.md)，在曲线编辑器中选择**插件参数**，再选择实例。VST2 需输入从零开始的参数索引，VST3 和 CLAP 则用十进制参数 ID。例如，VST2 的 `plugin:fx:vst2_42`、VST3 的 `plugin:fx:vst3_42` 或 CLAP 的 `plugin:fx:clap_42` 指向实例 `fx` 的 42 号参数，归一化取值为 0 到 1。宿主停止时仍可使用 `edit_curves` 和 `sample_curve`。宿主获批后，用 `query` 查询 `parameters`，查找可自动化的参数 ID。曲线无法启动插件。

在 macOS arm64 上，可在同一编辑器中选择 [Audio Unit](audio-units.zh.md)。十进制参数 ID 42 对应 `plugin:fx:auv2_42` 或 `plugin:fx:auv3_42`。ID 范围为 0 到 4294967294，不能有前导零。数值归一化到 0–1。格式必须与实例一致。

- **曲线源与点。** 指定源 ID 和正数长度，长度上限为 131072 拍。每个点依次写源 ID、点 ID、局部拍、0 到 1 的值和出段形状。第一个点位于第 0 拍，源内的拍位置和点 ID 分别唯一。最后一个点之后保持末值。可用 `linear`、`hold` 或 `bezier x1 y1 x2 y2`。两个控制柄都用源内的绝对坐标，拍位置在该段内依次排列，值在 0 到 1 之间。可用 `incoming y` 设置左极限，用 `step y` 保留切分处的开关值。
- **实例。** 依次指定实例 ID、源 ID、工程起始拍、正数时长、目标地址、变换 ID，以及源取值为 0 和 1 时对应的两个不同的原生值。实例 ID 和变换 ID 在工程内分别唯一。每个工程最多有 4096 个实例。同一目标的实例可以首尾相接，交界拍归后一个实例。时间映射负责将工程拍换算成秒。
- **目标。** 可用 `track:keys:gain`（−90 到 +12 dB）或 `track:keys:pan`（−1 到 1）。在 `midi:keys:1:cc:11` 中，将 1 换成 1 至 16 的通道号，将 11 换成 0 至 127 的控制器编号。CC 与 `midi:keys:1:channel_pressure` 的取值为 0 至 127。CC64 在下一点之前保持当前值。`midi:keys:1:pitch_bend` 的值为 −8192 到 8191，中心为零。`track:keys:velocity` 在音符起点取值，范围为 1 至 127，音符原有力度保持不变。MIDI 映射端点必须为整数。采样值取最近整数，正好居中时向远离零的方向取整。`mock:keys:reverb` 保存 0 到 100 的百分数，不加载插件。
- **读取。** 用 `query` 查询 `curve_sources`、`curve_instances` 或 `curve_points`。可按 `target` 筛选实例，按 `source` 筛选点。调用 `sample_curve` 时传入 `address` 和工程拍 `beat`，读取力度时用 `note_id` 代替 `beat`。上例第 5 拍的结果依次为 65、85 和 20%。在实例之外，含 `get_parameter` 在内的混音参数读取沿用已有轨道点或基础值，力度取音符原值，其他目标返回 `null`。读取曲线不会启动播放。
- **播放和音频导出。** 引擎在每个音符实例的起点读取一次力度，每次重复分别计算。编排音符使用轨道的 MIDI 通道，默认为 1。实时声部区分 1 至 16 各个通道。内置乐器用 CC1 控制频率为 5 Hz、深度最高为 50% 的震音，CC7 控制音量，CC11 控制表情，CC64 在值达到 64 时开启延音。弯音可上下各调两个半音，通道压力最多将增益加倍。编排音符可延续到松开踏板或工程结束，仍受声部数量限制。
- **时序。** 混音自动化按工程拍位跟随变速和变拍。引擎在预先算好的立体声增益控制点之间插值，并补偿各通道的延迟。MIDI 控制值在映射后的点和实例边界更新，中间值按工程时间轴上约 4 毫秒的间隔更新。CC64 在两点间保持原值。两个实例相接时，新实例优先。实例最后一帧结束后恢复原有值。自动化过密时，准备计划所需的点数可能超过 2,000,000，引擎会在使用新计划前报错。
- **状态恢复。** 跳转、替换计划、循环回绕或从乐段中途开始导出混音和分轨时，引擎都会恢复该位置的音符、踏板和控制值。停止时监听使用推子基础值。音频导出使用任务冻结的工程，不含实时覆盖值。编号 0 至 119 中的其他 CC 可由内部事件接收端读取，内置乐器没有相应的声音映射。CC120 至 CC127 和模拟目标可以编辑，但不影响播放。曲线不会向硬件发送消息或加载插件。
- **MIDI 顺序。** 导入和录制的点使用 `hold`。同拍最后一条消息决定该拍的值。要在导出时保留全部消息，可以在点的行尾写 `midi 5 before 2 0.5`。这表示第 2 条消息的归一化值为 0.5，随后第 5 条消息将其改为当前点的值。对应的 JSON 为 `midi: {"order":5,"before":[[2,0.5]]}`。前序消息也计入点数上限。`before` 各对的序号须严格递增并小于 `order`。

一次 `edit_curves` 可按顺序提交 1 至 128 项修改。`add_source` 需要 `source: {id,length,points}`，`add_instance` 需要 `instance: {id,source,start,length,target,transform:{id,from,to}}`。`update_instance` 需要 `id` 和 `start`、`length`、`target`、`from`、`to` 中要改的字段。`delete_instance` 或 `delete_source` 需要 `id`。解除最后一个实例的共享或删除它后，原曲线源仍可复用。要删除源，先用 `filter: {"source":"rise"}` 查询 `curve_instances` 并移除引用。

下例更改单个实例的映射，复制它的源并在副本上绘制。将这个对象作为 `preview_transaction.edits` 中的一项，在外层传入当前修订号。丢弃预览即可取消，提交时将同一批修改发给 `transaction`。

```json
{"op":"edit_curves","changes":[
  {"action":"update_instance","id":"expr","from":25,"to":95},
  {"action":"detach","id":"expr","source":"solo"},
  {"action":"replace_range","source":"solo","start":0.5,"end":1.5,
   "points":[{"id":"p","beat":0.5,"value":0.2,"curve":"bezier","handles":[[0.6,0.1],[1,1]]},
             {"id":"q","beat":1.25,"value":0.9,"curve":"hold"}]}
]}
```

用一个排好序的数组提交整条笔画。第一点位于 `start`，其余点须早于 `end`，仅当终点为源末尾时允许写入该终点。引擎会切分跨界的曲线段以保留区间外的形状。点的默认插值为 `linear`。JSON 中的边界值使用 `incoming` 和 `step_value`。修改共享源会影响所有关联实例。脚本有 `project.read` 权限时可读取 `ctx.project.curves` 并调用 `ctx.sample_curve(address, beat=5)`，与时间换算和事件分页合计最多读取 64 次。有 `project.write` 权限时，可在事务中调用 `tx.edit_curves(changes)`。

通过[实例变换链](curve-links.zh.md)可依次应用非破坏性变换、关联复制、保存工程预设和烘焙。可在 `curve_instance` 行末追加变换，也可在独立的 `curve_preset` 行中保存具名变换链。用 `query` 查询 `curve_instances` 和 `curve_presets` 即可读取。

用 `brush` 将笔画与输入合并。用 `set_link` 让两栏共享时间位置或归一化数值。用 `bind_note` 按音符实例 ID 跟随其起点和时长。在工程文本中，用 `note OCCURRENCE_ID` 代替起始拍和时长，在各变换前写入 `link time DRIVER` 或 `link value DRIVER`。

### 查找和打开插件

在 Windows x64 上，通过**设置 → 插件**检查[搜索目录和扫描结果](plugin-discovery.zh.md)。Windows 默认恢复已保存的插件列表。点击**查找插件**可建立或手动刷新列表。若要增量检查，请勾选**启动时检查插件变化**并点击**保存目录**。在轨道头选择乐器，或在混音台对应的通道条上选择效果器。只启动可信的插件。使用默认绑定时，双击已放置插件的槽位即可打开[插件容器](plugin-wrapper.zh.md)。若启动失败，请在**检查器 → 插件设备**中核对实例，并参阅[宿主分组与诊断](plugin-host.zh.md)。内嵌编辑器使用原生输入，过渡期间可短暂显示只读纹理。采集或交互失败时，请选择**独立窗口**。

### 多条轨道共用一个乐器

可使用 [FL Studio Multi](fl-studio.zh.md) 或其他兼容 Windows x64 的 VST2、VST3 或 CLAP 乐器。将乐器放在设备轨道的首个插入位，每个声部各用一条 MIDI 轨道。所有声部轨道（包括 OUT 1 所在的设备轨道）都不能含有媒体片段或冻结片段。在乐器内给各声部分配不同的 MIDI 通道和输出总线。核对外层插件的音符输入和输出总线。载入工程或编辑映射不会授予插件运行权限。

选择设备所在轨道，打开**检查器 → 插件设备 → 乐器声部**，查看**可用输出数**。布局未知时，请先启动乐器再添加次级输出。选择**添加声部**或三声部模板，核对草稿后选择**应用声部**。FL 混音器插入轨上的效果在返回前生效。要处理返回后的信号，可在 Velto 的接收轨道上添加插入效果器。

调用 `list_plugin_devices` 取得当前修订号 `revision`、实际设备 `devices` 和逻辑声部 `parts`。用 `set_instrument_parts` 替换一个实例的整张声部列表。例如，`keys` 轨道上已有实例 `rack`，并且已建好 `bass` 轨道，可先预览以下编辑，再以同一修订号调用 `transaction` 提交。

```json
{"op":"preview_transaction","revision":42,"edits":[
  {"op":"set_instrument_parts","instance":"rack","parts":[
    {"id":"piano","instance":"rack","track":"keys","name":"FLEX","midi_channel":7,"output":1,"mixer_insert":5},
    {"id":"low","instance":"rack","track":"bass","name":"Sytrus","midi_channel":1,"output":3,"mixer_insert":8}
  ]}
]}
```

- 声部 ID 在工程内唯一，最长 123 字节。每条轨道只能分配一次。每个实例最多有 16 个声部。为各声部分配不同的 MIDI 通道，取值为 1 至 16。输出编号也不能重复。请选用乐器支持的通道和输出。设备轨道使用 OUT 1，其他 OUT 编号可以不连续，也可以超过 16。选填的 `mixer_insert`（1 至 500）记录在内部混音器手动选择的插入轨。修改这个数字不会改动内部混音器。
- 输出 3 对应辅助总线 2。引擎在主轨道创建 0 dB 的 `part_low` 发送，电平可按普通发送调节。要更换目标或移除发送，请编辑声部列表。注意避免主输出与各路返回重复传回同一份声音。更改总线布局后请重新启动受影响的分组。经验证的桌面无需再确认。
- 省略一个次级声部即可解除其关联，传入 `[]` 可清空整张映射。工程会保留轨道、片段和共享设备。替换或删除主设备前需解除声部关联。每笔事务共用一步撤销。插件状态和原生编辑器归实际设备所有。
- Node 客户端使用 `client.setInstrumentParts(revision, instance, parts)`，受信 Python 动作使用 `tx.set_instrument_parts(instance, parts)`。读取 `ctx.project.instrument_parts` 需要 `project.read` 和 `plugins.read`，写入需要 `project.write` 和 `plugins.write`。该操作只修改路由配置。

### 映射 VST3 参数

按[宿主适配器示例](adapters.zh.md)注册自编的范围映射，在启动引擎时传入 `--adapter-host store match.json sha256`。启动对应的 VST3 实例后，查询 `parameters`，选用 `value_source` 为 `host_controller` 的行。将含当前代次的地址原样传给 `get_parameter` 或 `set_parameter`。映射值使用清单声明的单位。每批修改只涉及一个实例并共用一步撤销。重新启动宿主后请重新查询地址。

打开 Windows VST3 编辑器不会授予控件读取权限。若要单独授权读取一个数值字段，请按[无障碍映射](adapters.zh.md)的说明使用 `--adapter-access store match.json sha256`。`editor_range` 行只读。脚本还需要 `windows.control`。

### 离线插件参数

在已绑定的实例上打开**检查器 → 插件设备 → 参数**。也可以展开已绑定但未放置的状态。拖动或输入数值，选择枚举项，切换开关，或编辑文本和曲线点后选择**应用**。每次改变值的手势只提交一项编辑，并检查修订号。[自建面板](studio.zh.md)可为已放置的设备使用同一组控件。

`query` 和 `get_parameter` 的插件参数行都包含以原生单位表示的步长 `step`，从 `min` 或零开始计算。步长为 null 时不限制网格。整数步长默认为 1。`declared_automatable` 表示提供方声明的自动化能力。请用 `automatable` 判断引擎当前是否支持自动化，离线时为 false。

按[适配器示例](adapters.zh.md)在工程副本上启动引擎，传入 `--adapter-fixture store match.json` 显式绑定一个模拟实例。用 `{"entity":"parameters","filter":{"instance_id":"fx"}}` 查询，将返回的地址（如 `plugin:fx:mix`）传给 `get_parameter` 或 `set_parameter`。未绑定的占位实例不授予任何访问权限。引擎不会运行插件代码。

要使用[用户编写的离线映射](adapter-runtime.zh.md)，请在本机用 `tools/adapters.py run` 运行已批准的处理器，启动引擎时传入 `--adapter-runtime store plan.json sha256`。只有指定的模拟实例能使用这些经摘要核验的映射。可写参数的 `write_source` 会标明写入所用的提供方和来源。

使用[模拟编辑器](adapter-runtime.zh.md)时，在生成映射时用 `--window FIELD read` 或 `--window FIELD read-write` 逐个申请字段，并授予 `--allow windows.control`。启动时，在该映射后追加 `--adapter-editor INSTANCE`。使用前请查询当前地址，窗口字段的键包含编辑器代次。

轨道和插件的参数行都返回描述版本 `version`、`provider`、`source`、`type`、`unit`、`min`、`max`、`choices`、`readable`、`writable`、`automatable`、`realtime` 和 `undoable`。请根据当前参数行选择值。插件事务或预览可混用同一实例的 `set_parameter` 和 `edit_plugin_parameter`，合计最多 128 条，其他编辑请另行提交。拖动时以初始修订号调用 `preview_transaction` 预览拟议的修改，松手时只调用一次 `transaction`。整批修改生效后只增加一条[工程历史](plugin-history.zh.md)记录。

### 编排编辑与音频路由

从最新的 `get` 结果中读取 ID 和版本号。每个片段都有轨道内唯一的 `id` 和工程内唯一的 `uid`。跨轨移动时，即使目标轨道内有同名片段而必须更换局部 ID，UID 仍保持不变。调用 `edit_note` 或 `edit_clip` 时，传入当前轨道 ID 和任意一种片段标识符。

**移动窗口。** 拖动标题区域即可移动 Velto 的各个窗口和对话框。移动模态对话框时仍无法操作下层控件。系统文件选择器和厂商编辑器各自处理自己的控件。

**重排轨道。** 在编排中拖动轨道头，预览轨道头、片段和展开的自动化子轨的新顺序。关闭**设置 → 外观 → 配色 → 界面动效**后，轨道和面板会立即显示预览位置。单击会选中轨道，拖动时选区仍跟随原来的轨道。在轨道区域内松开会提交一个 `transaction`，其中只含一条 `edit_track` 更新。例如，在 `edits` 中放入 `{"op":"edit_track","action":"update","track":"keys","position":0}` 可将 `keys` 移到首位。请在事务上提供当前 `revision`。撤销一次即可还原顺序。取消拖动、拖到区域外松开、放回原位或拖动期间收到新修订号，都不会提交重排。修订号变化会使框选范围失效。

- **轨道。** 使用 `action: add` 时省略 `track`。使用 `update`、`duplicate` 或 `delete` 时提供已有轨道的 ID。创建、修改或复制时可以设置名称、音色、颜色、位置和输出。删除总线前，先把接入它的轨道改接到其他输出。工程中至少要保留一条轨道。
- **片段。** 使用 `add` 并省略 `clip` 来新建空片段，默认从第 0 拍开始，长度为一小节。`update` 或 `duplicate` 需要提供已有片段的 ID。`start` 从工程起点按拍计算。长度可用 `length` 指定拍数，或用 `bars` 指定整小节数，二选一。副本默认紧接原片段末尾。缩短片段会裁去新终点之后的音符。使用 `delete` 时，除操作类型和版本号外只需指定轨道与片段 ID。
- **切分与裁剪。** 使用 `split` 时，`at` 从工程第 0 拍算起，必须严格位于片段内部。4/4 拍下，`at: 6` 对应第 2 小节第 3 拍。也可以用 `length` 或 `bars` 指定左侧长度。裁剪 MIDI 片段时，使用 `trim` 和工程拍位 `start`、`end` 指定要保留的片段内非空区间。每段只保留区间内的音符部分。恰好在切点结束的音符留在左侧，在切点开始的留在右侧，跨越切点的音符一分为二。左侧片段或裁剪后保留的片段沿用原 UID 和留存音符的实例 ID。右侧片段获得新的 UID 和音符实例 ID。其他片段的音乐内容不变。
- **音符。** 使用 `add` 时，提供以拍为单位的 `start` 和音高 `midi`。默认时长为一拍，力度为 96。使用 `update`、`duplicate` 或 `delete` 时，提供单个 `note_id` 或非空且无重复的 `note_ids` 数组。从 0 起算的 `index` 和 `indices` 取决于音符在 `clip.notes` 中的当前顺序，编辑后可能变化。批量修改或复制时，其他音符按所选首个音符的变化量同步调整。使用 `quantize` 时，以拍为单位指定正数网格间距 `grid`。省略选择参数可量化目标中的全部音符。
- **在播放头处切分片段**（`velto.split_clip`）。选中一个片段或跨轨框选，再选择**编辑 → 在播放头处切分片段**。Velto 只切分跨过播放头的所选 MIDI 和媒体片段。其他客户端可为每个目标片段各提交一条 `action: "split"` 的 `edit_clip`，使用相同的 `at`，合并到一次 `transaction` 中。
- **切分音符**（`velto.split_notes`）。在钢琴卷帘中选中音符，选择**编辑 → 切分音符**。在钢琴卷帘中或跨轨拖出时间选区时，按选区的两条边界切分。没有时间选区时，从片段起点算起，按所选音符内部的每条网格线切分。关闭网格后需先选定时间范围。首段保留原实例 ID，后续各段获得新 ID，所有分段均保留音高和力度。
- **自动切分音符。** 对 `edit_note` 使用 `action: "split"`，在实例范围内明确指定所选音符。传入按工程拍位计算的 `"range":{"start":1.5,"end":2}` 或以拍为单位的正数 `grid`，二选一。要切分示例工程的首个音符，可在 `transaction.edits` 中放入 `{"op":"edit_note","action":"split","track":"keys","clip":"keys:Ripple","note_ids":["keys:Ripple:n3e_0"],"grid":0.25}`。请使用 `get` 或 `query` 返回的 ID，在事务外层填写版本号。两条切分命令都会一次提交所有目标片段。切点与已有边界重合时跳过。整批修改可一步撤销，失败时不做任何修改。
- **实例编辑。** 默认使用 `scope: "instance"`，传入界面所示音符的 `id`、音高和相对片段起点的拍位。每次重复中的音符都有不同的 ID。若片段引用了共享音型、包含重复或移调，编辑时会为其创建独立音型。实例 ID 保持不变，`source_id` 改为指向新音型。
- **音型编辑。** 将 `scope` 设为 `"pattern"` 后，修改会作用于所有引用和重复。可以把界面所示音符的 `id` 或 `source_id` 传给 `note_id`。拍位相对音型起点计算，音高使用移调前的值。只要有一个片段的音高超出范围，整次修改就会被拒绝。

**跨轨选择。** 用 `query` 查询音符或片段时，可传入过滤条件 `{"tracks":["keys","pad"],"range":{"start":1.5,"end":3.25}}`。添加 `clip_uids` 可按 UID 同时筛选多个片段实例。左闭右开区间选取与其重叠的对象，包括区间开始时仍在延续的音符。音符行中的 `project_start` 是工程拍位，`start` 是片段内拍位。

将同一个对象作为 `selection` 传给 `get_context` 或 `execute_action`。可用 `clip_uids` 限定片段实例。省略 `note_ids` 可选择所有与区间重叠的音符，也可传入不重复的音符实例 ID 精确指定子集。空数组表示不选任何音符。单独传入 ID 时可以跨越整个工程。未知或重复的 ID、超出指定范围的实例都会令请求失败。提供 `tracks` 或 `clip_uids` 时，单数形式的 `track` 和 `clip` 只描述焦点，否则用于限定选区。显式选区不会继承桌面焦点。快照按轨道、片段和音符顺序列出音符。使用各音符的轨道、片段 UID 和实例 ID，在一个 `transaction` 中修改整个选区，即可一次撤销。

加载工程文本时，引擎会自动推算缺失的 ID。手工编辑时请保留已有的 `uid` 和 `id` 标记。例如，`note 1:1 A4 1 80 id lead` 将局部标识符固定为 `lead`。同一音型内各个源音符的标识符必须唯一。对于和弦和步进序列，Velto 会为展开的每个音符分配标识符。通过接口移动音符、改变音高或力度时，其 ID 不变。直接修改文本可能改变推算出的 ID，请始终从引擎获取当前值。

**移动播放头。** 按默认鼠标绑定，单击编排标尺的段落名行或小节数字行，每次松手都会发送一次 `seek`，播放时或连续点击时也一样。拖动标尺顶部的小三角可预览位置。放大后，将三角拖到左右边缘附近并停留，视图会自动滚动。松手时只发送一次 `seek`，定位范围限于整曲起止之间。取消拖动会恢复原视图。循环和选区保持不变。

**循环范围。** 单击**循环**切换循环播放。右击同一控件可按工程拍位编辑**起点**和**终点**，在**更多控件**中也可这样操作。有焦点片段时，可点击**选中片段**使用它的起止位置。点击**整曲**可恢复完整范围。在标尺任一行拖动可划定范围，拖动不会触发定位。若两端吸附到同一拍位，原范围保持不变。拖动标尺下方色带的任一端可调整对应边界，拖动中段可平移范围，长度不变。默认双击色带可将范围重置为整曲。也可在标尺的右键菜单中选择**重置循环范围**（`velto.reset_loop_range`）。两种重置方式都会调用 `set_transport` 并传入 `{"loop_start":0,"loop_end":0}`，终点随工程长度变化。设置边界不会改变循环开关、选区或工程历史。

**轨道开关。** 编排和混音台中的 M 和 S 互斥，多条轨道可以同时独奏。在主题设置中可分别调整静音和独奏按钮的启用颜色。使用轨道数量旁的**全部关闭 M/S** 或调用 `velto.clear_mute_solo`，一次清除所有轨道和总线的两种状态，包括屏幕外的轨道。需要全局编辑权限。一次撤销即可恢复，全部已关闭时不写入工程。

**取消选择片段。** 右击编排标尺，选择**取消选择片段**，可清除当前框选范围，或取消片段选择并保留轨道选择。只有框选范围时，在本地清除即可。通过 API 取消片段选择时，调用 `select` 并只传入该片段所在的 `track`。标尺下方的色带表示循环范围，取消选择后仍然保留。只有循环范围时，**取消选择片段**不可用。详见[标尺绑定](keymaps.zh.md)。

**在编排中框选。** 使用**选择**工具时，可从网格任意空白处开始框选，包括四边和四角的留白。正反向拖动均可，框边不吸附。移动片段和调整长度仍遵循吸附设置。

单击空白处会清除片段选择和框选。纵向所在行决定选中哪条轨道，横向位置决定播放头定位到哪里。在轨道左右的时间留白中单击，只选轨，不定位。在轨道上方或下方的有效时间内单击，只定位。单击两个方向都在范围外的角落，只清除选择。

钢琴卷帘的**全选音符**和框选会持续标出每个选中的音符。仅悬停不会点亮选区。右击并选择**取消选择音符**可保留打开的片段和播放头位置。在 FL Studio 预设下，有选区时单击空白只取消选择，下次单独单击才新增音符。

在示例副本上试试下面的命令。它会新增一条总线，把 `keys` 接入这条总线，打开节拍器，并将循环区间设为第 2 小节开头至第 4 小节开头。

```powershell
$session = (& $velto get | ConvertFrom-Json).result
if ($session.document.error) { throw $session.document.error }
$bus = @{ revision = $session.revision; action = 'add'; name = 'Bus' } |
    ConvertTo-Json -Compress | & $velto edit_track - | ConvertFrom-Json
if (-not $bus.ok) { throw $bus.error }
@{ revision = $bus.result.revision; action = 'update'; track = 'keys'; output = $bus.result.status.track } |
    ConvertTo-Json -Compress | & $velto edit_track -
'{"metronome":true,"loop_start":4,"loop_end":12,"master_gain":-3}' | & $velto set_transport -
'{"enabled":true}' | & $velto loop -
```

**静音与独奏。** 开启其中一项会在同一次编辑中关闭该轨道的另一项。关闭一项不会开启另一项。若轨道组启用了相应的联动，Velto 会将请求的开关值同步给其他成员。组外轨道的独奏状态保持不变。单条 `set_track` 请求同时开启两项会返回 `invalid`。同一事务内的多条编辑按顺序生效。若旧源码中两项都已开启，读取时静音优先，直到切换状态。撤销会恢复原文。

静音总线会关闭经过它的路径，并行的直连输出仍然畅通。独奏总线时可听到接入它的轨道，但不会混入这些轨道并行输出的干声。独奏信号源会保留它的下游路径，排除接入同一总线的其他信号源。侧链接入独立端口，信号不会混入目标的主信号。

### 发送、侧链与插入顺序

**混音台画布。** 拖动轨道、总线或主输出的标题，即可在[混音台画布](mixer-network.zh.md)上移动节点。各工程的节点位置和折叠状态保存在 `desktop.mixer_layouts` 中。移动节点不会改变编排顺序、路由或工程历史。拖动主路输出可改接轨道，拖动 **+** 可保留主路并添加发送或侧链。要编辑网络内部连线，请打开**效果链**。

在**混音台**工具栏点击**添加总线**，创建一条普通轨道。面板较窄时，在 **…** 菜单中找到该选项。然后在源轨节点上打开**发送与插入**对话框，在**添加发送**中选择这条总线。将发送设为**推子前**，发送就不受源轨增益和声像影响。如需侧链，先在目标轨道上添加插入位，再从源轨的发送菜单中选择该插入位。点击**前移**和**后移**可以调整顺序，已有连接保持不变。

在示例工程上可以一起预览以下修改。第一条发送接入 `pad` 的主输入，第二条提供独立的侧链输入。将 `revision` 换成当前修订号，使用 `transaction` 提交。

```json
{"op":"preview_transaction","revision":1,"edits":[
  {"op":"edit_routing","track":"pad","kind":"insert","action":"add","id":"input","latency_frames":64},
  {"op":"edit_routing","track":"keys","kind":"send","action":"add","id":"room","target":"pad","tap":"pre","gain_db":-9},
  {"op":"edit_routing","track":"kick","kind":"send","action":"add","id":"key","target":"pad:input"}
]}
```

- **标识与编辑。** 同一轨道内，同类对象的 ID 必须唯一。`add` 时省略 `id` 可自动分配。`update` 时提供 ID 和待改字段。`delete` 时除轨道和类型外只需提供 ID。移除目标前先断开接入的路由。脚本编辑需要 `project.write`。
- **发送电平。** `target` 可填轨道 ID 或 `track:insert[:bus]`。默认为 `post` 和 0 dB。通过 `gain_db` 调整 −90 至 +12 dB 的电平，也可以用 `set_parameter` 写入 `send:keys:room:gain`。通过 `query` 发现参数，用 `get_parameter` 读取基础值。发送增益不接受 `record_at`。
- **插件总线。** VST2、VST3、CLAP 和 Audio Unit 均以 0 号总线为主通路。在工程文本中，辅助总线编号和乐器 OUT 编号均写成 1 到 4294967295 的十进制整数，不带正负号或前导零。这是语法允许的范围，实际布局和资源由[宿主](plugin-host.zh.md)在启动时核对。空插入位只接受侧链 1。使用辅助输出须先放置设备。离线接线不会加载插件。
- **选择总线。** `send key pre bus:input 0` 送到侧链 1。将 `target` 设为 `bus:input:2` 可送到侧链 2。发送来源可选**辅助输出**，或将 `tap` 设为 `insert:bus`。例如，`send snare drums:31 room -6` 从插入位 `drums` 的辅助输出 31 取出信号，跳过后续插入位和推子，以 −6 dB 送到 `room`。中间各路无需创建发送。可在路由图的相应连接上核对 `input_bus` 和 `output_bus`。脚本更改插件侧链、辅助发送及其电平需要 `project.write` 和 `plugins.write`。更改已连接的总线集合后，请重新启动受影响的插件组。
- **对齐。** 插入位的 `position` 从 0 起算，默认追加到末尾。每个插入位可预留 0 至 16,384 帧，默认为 0。在各总线、侧链汇合点和主总线上，引擎会延迟较短的分支，使其与最晚到达的输入对齐。调用 `get_context` 并指定 `fields:["graph"]`，可查看顺序、启用的连接、补偿帧数和总延迟帧数。脚本读取该计划需要 `graph.read`。
- **并行调度。** 调用 `get_context` 并指定 `fields:["graph"]`。`graph.channel_levels` 中的每个数组列出一层可独立执行的通道节点 ID。例如，两条轨道接入同一条总线时可以同在第一层。即使其中一条只给侧链提供信号，总线也要在两条轨道之后执行。引擎自动决定并行处理的工作量。`graph.order` 保留叠加各路输入的稳定顺序。读取计划不会修改工程或历史。
- **限制。** 每条轨道最多容纳 16 条发送和 16 个插入位，全工程两类合计不超过 2,048 个。每条路径的延迟上限为 65,536 帧，整张图最多为延迟预留 2,097,152 个立体声帧。目标缺失、环路（含侧链）和越界编辑都会在保存前被拒绝。

### 素材引用与媒体片段

在 [Media.veltopack](../examples/Media.veltopack) 中，`media voice "Media/voice.wav" 12` 声明一个 12 秒的素材。在轨道里，`media_clip intro 2:1 voice 1.5 3` 将素材的 [1.5, 4.5) 秒放在第 2 小节。可选的素材时长限制每次使用的范围。各引用有工程内的 ID，实例遵循与 MIDI 片段相同的片段 ID 和可选 `uid` 规则。每个工程最多有 4,096 个引用和 20,000 个片段。编辑实例不会更改原件。

在**浏览器 → 媒体素材**中选择授权文件夹里的 WAV 或 AIFF。**在播放头位置添加**会导入副本并放到选中轨道上，一次即可撤销。以下直接请求在 `keys` 轨道的第 4 拍处开始放置，必要时会按工程终点裁短。请换用当前修订号和未使用的素材 ID。

```json
{"op":"edit_media","revision":7,"action":"add","id":"voice","path":"takes/voice.wav","placement":{"track":"keys","start":4}}
```

- **时间。** 起点、切分点和裁剪范围按工程拍位指定。素材起点默认为零。新增、更新和复制时可指定正数 `duration_seconds`、拍数或小节数，三者选一。用 `edit_clip` 为已有素材引用添加片段时，默认时长为素材声明的时长减去偏移量。若时长未知，片段按起点处的拍号占一小节，最长到工程终点。上例中的 `edit_media` 导入则使用文件的实际时长，同时受已声明的时长和工程终点限制。移动片段或编辑时间映射会保持素材秒数，重新计算片段占用的拍数。裁剪和切分按跨越速度渐变和拍号变化时实际经过的时间计算。片段必须位于工程内，且不能超出已声明的素材总时长。
- **路径。** 直接调用 `edit_media` 新增或重链时，可使用本地绝对路径或相对于外层工程包的路径。导入外部素材需要读取权限，引擎会核验内容并准备副本。直连会话会一并保存待写入的工程修改。受管会话中须明确提交草稿才能发布。`Media/` 仅用于已知包成员。事务、提案和源码编辑可以引用已有包成员，不能导入外部文件。
- **恢复。** 点击**检查文件**或调用 `check_media` 刷新 `available`、`missing`、`not_file` 或 `inaccessible` 状态，不改变历史。可用表示常规文件存在。选中引用并修改路径，再点击**重新链接全部实例**，或调用 `edit_media` 并指定 `action: "relink"`。所有实例都会保留，未重新指定总时长时也会保留原值。请主动检查新路径。撤销可恢复原路径。只有未使用的引用才允许 `delete`。
- **自动化。** 查询 `media` 获取素材引用，查询 `clips` 时按 `filter.media_id` 筛选实例。每个媒体片段都有 `media.source`、`media.offset_seconds` 和 `media.duration_seconds`。脚本需要 `project.read` 才能读取 `ctx.project.media`，编辑需要 `project.write`。单独调用 `velto.check_media` 需要 `media.read`、`project.read` 和 `actions.invoke`。已完成的任务包含 `media.items`。预览和事务中不能检查文件。

### 为播放与导出加载素材

1. 对外部文件，请使用 `--media-dir` 或启动器的 `-MediaDir` 指定供读取的专用文件夹。只授权需要共享的文件和能力。不能使用驱动器根目录、链接或回退到父目录的路径。内嵌的录音和冻结素材无需外部授权。
2. 直接导入外部素材时会自动准备副本。以后重新加载时，请查询 `media` 并准确复制当前的 `path`。例如在出厂 Media 工程包的**动作 → prepare_media** 中使用 `{"revision":7,"id":"voice","action":"load","path":"Media/voice.wav"}`，替换为最新修订号。导入的文件会获得新的 `Media/import_…` 名称。加载成功时 `prepared` 为 true。后续加载可带上返回的 `fingerprint` 来要求内容一致。
3. 播放或导出编排。使用同一素材 ID 的实例共享已加载的快照。引擎在轨道插入位和推子之前分别应用各实例的裁剪、方向、增益和淡化。重叠片段会叠加，交叉淡化的两侧也会分别参与混合。共享片段曲线在有效区间内优先于对应的局部设置。

- **文件。** 使用单声道或立体声 WAV、AIFF，支持 8、16、24 或 32 位整数 PCM，WAV 还支持 32 位浮点。采样率必须是 1 至 768000 Hz 的整数。声明的帧数和采样率需与文件一致，声明的时长不能超过文件时长。[工程包](project-packages.zh.md)的内嵌和链接素材每个文件最多 256 MiB，两者合计最多 1 GiB。直接导入和收集素材时，每个文件仍不得超过 256 MiB。
- **存储空间。** 请为完整复制和校验预留时间和临时磁盘空间。使用 `prepare_media` 加载超过 16 MiB 的已有引用时，引擎会使用临时文件。若新增解码帧会使常驻内存的立体声帧超过 512 MiB，较小的文件也会转用临时文件。临时快照合计最多 8 GiB、256 个文件。两种额度都计入导出任务保留的快照。可卸载闲置素材来释放空间。只要失败或已取消的导出仍可重试，任务就会继续保留快照。
- **长编排。** 重叠片段分别计入播放或导出计划。计划中的立体声帧超过 256 MiB 时，后台线程会分段预读。跳转后的计划仍需流式读取时，才会新建预读窗口。若数据页未能按时就绪，播放会停止，原因见 `status.audio_error`。离线导出会等候所需数据页，读取失败时导出也会失败。
- **有效期。** 每次加载为会话读取一份快照并复核文件指纹。重新加载失败会保留上次的快照。磁盘文件变化或客户端断开连接都不会自动刷新快照。重新加载时仍要校验工程包或链接清单记录的文件指纹。要采用变化后的内容，请用 `edit_media` 导入替换文件。卸载时只需在 `action:"unload"` 之外提供 ID 和版本号。更改引用路径或边界、删除引用、切换工程或重启也会释放会话中的副本。加载和卸载都不改变工程历史。
- **离线片段。** 播放会跳过无法使用或越界的片段，并在 `status.audio_error` 报告首个问题。导出需要备齐指定范围和路由实际用到的素材。缺失时，整批任务会在启动前被拒绝。已受理的任务及其重试会保留原素材数据，即使之后卸载素材、修改文件或切换工程也不受影响。
- **处理能力。** 原生媒体支持[独立变调、时间伸缩和 Warp](media-stretch.zh.md)。`clips` 查询对合法媒体返回 `unsupported_processing: []`，对 MIDI 返回 `null`。请另查 `media` 中的 `prepared`。ARA 绑定即使旁通也保留原有时间映射和自动化限制，启用时须有匹配且已获准的端点。
- **脚本。** 单独调用 `velto.prepare_media` 需要 `actions.invoke`、`project.read`、`media.read` 和 `files.read`，可在已完成任务的 `media` 中查看结果。预览和事务不能加载或卸载文件。检查可用性、打开工程或恢复布局都不会授予读取权限。

### 读取波形

受管桌面需要全工程 `files` 权限才能查看波形。失去权限后会清除峰值缓存，`media_generation` 变为 `null`。较窄的片段等待时显示横线，不可用时显示叉号。缩放或滚动时只请求每个片段可见部分的峰值。桌面对普通片段和冻结片段的有符号峰值使用固定对数刻度。显示变换保留静音，不改变接口返回的线性峰值。

点击**准备素材**后，编排区会显示可见片段的素材峰值，取自增益、淡入淡出和效果处理之前。即使缺少对应的处理器，波形仍会跟随速度图、裁剪、偏移、反向、伸缩和时间锚点。引擎为每份已准备的素材建立共享峰值索引。查询时可能从已校验的临时副本中读取部分数据块。查询不会重新打开原件，也不会改变工程或撤销历史。

1. 查询 `clips` 获取实例 UID 和拍位范围。假设上例的 `keys:intro` 覆盖第 4 到第 6 拍，可用当前修订号调用 `read_media_peaks`，参数为 `{"revision":7,"clip_uid":"keys:intro","start":4,"end":6,"columns":1500}`。半开区间必须位于片段内，按工程拍位等分为 1 至 65,536 列。
2. 返回值包含 `revision`、`media_generation`、`clip_uid`、素材 `id`、`prepared`、`start`、`end`、`columns`、`offset`、`next_offset` 和 `peaks`。每列用一对带符号的 `[min,max]` 表示两个声道合计的最低值和最高值，各列按工程时间排列。放大后，多列可能共用同一帧。素材未加载时返回 `prepared:false` 和空数组，没有下一页。实例超出已加载素材范围时会报错。
3. 从 `offset` 为 0 开始。每页的 `limit` 为 1 至 1,024 列，默认 1,024 列。保持区间和总列数不变，用返回的 `next_offset` 继续读取，直到它为 null。后续请求都传入第一页的 `media_generation`。将其与 `get` 或 `sync` 的结果比较，即可在工程修订号不变时识别素材的加载和卸载。遇到 `conflict` 时，刷新这两个值并从头开始。断开连接时丢弃缓存的页面。

受信任的 Python 脚本有 `project.read`、`media.read` 和 `files.read` 权限即可调用 `ctx.read_media_peaks(clip_uid, start, end, columns, offset=0, limit=1024, media_generation=None)`。单独提交 `velto.read_media_peaks` 动作还需要 `actions.invoke` 权限，分页结果位于已完成任务的 `media` 字段中。

### 非破坏性媒体片段编辑

可用**动作**或 API 编辑实例，全程无需打开原文件。跨轨移动后仍使用当前轨道和稳定的片段 UID。先用 `preview_transaction` 预览以下编辑，再以相同版本号提交 `transaction`。本例假设 `keys:intro` 实例至少有一秒长，且偏移后仍在素材范围内。

```json
[
  {"op":"edit_clip","action":"slip","track":"keys","clip":"keys:intro","offset_seconds":0.5},
  {"op":"edit_clip","action":"update","track":"keys","clip":"keys:intro","gain_db":-3,"reverse":true,"fade_in_seconds":0.1,"fade_in_shape":"equal_power","envelope":[{"id":"a","seconds":0,"gain_db":-12},{"id":"b","seconds":1,"gain_db":-3,"curve":"hold"}]}
]
```

- **范围。** 如需精确声明帧数，可写 `media voice "Media/voice.wav" frames 576000 48000`，也可在 `edit_media` 中同时提供 `frames` 和 `sample_rate`（每秒帧数），省略 `duration_seconds`。对应的秒数可分别改用 `offset_frames` 或 `duration_frames`。用 `query` 查询 `clips` 时，`source_frames` 是由 `start` 和 `end` 表示的左闭右开区间，未声明帧信息时为 null。两个绝对端点分别四舍五入到最近一帧。空区间和越界区间会被拒绝。
- **边界。** `trim` 接受与片段交叠的工程拍位区间 [start, end)。保存重开后仍可向外拉回任一边界，最远到素材和工程边界。`slip` 设置素材的绝对偏移，片段位置和长度不变。`reverse` 改变片段哪一端对应素材区间的起点。切分后左段保留原 UID。左右两段及副本都有独立的设置和包络点，共用原素材 ID。新切口默认没有淡化。
- **淡化。** 新增、更新或复制时，用非负的 `fade_in_seconds` 和 `fade_out_seconds` 指定时长。两端的 `fade_in_shape` 和 `fade_out_shape` 可选 `linear`（默认）、`equal_power` 或 `s_curve`。如需匹配两端，使用 `action:"crossfade"`，传入左侧 `clip`、右侧 `other_clip` 和可选的 `shape`（默认 `equal_power`）。两个片段必须在同一轨道上部分重叠。引擎将两端的淡化时长同时设为重叠部分的实际秒数，整次操作可一步撤销。此后两端可独立编辑。
- **增益。** `gain_db` 的范围为 −90 到 +12 dB，默认为 0。`envelope` 是包络点数组，各点 ID 互异，按片段内秒数递增排列，增益单位为 dB。到下一点的区段可选 `linear` 或 `hold`。空数组会清空包络。工程文本在时长后追加选项，例如 `gain_db -3 reverse true envelope a:0:-12:linear,b:1:-3:hold`。以 `x_` 开头的选项保留一个不带引号的单词值。裁剪时会平移局部时间并保留隐藏点。用 `query` 查询 `automation` 时，隐藏点的 `beat` 为 null。
- **地址。** 按 `{"clip":"keys:intro"}` 筛选 `parameters`，用 `get_parameter` 和 `set_parameter` 读写 `clip:keys:intro:gain_db` 或返回的其他地址。写入增益时，`record_at` 和 `edit_automation` 使用工程拍位，可取片段终点。首个局部点之前使用基础值。通过 `edit_curves` 关联的共享曲线实例在有效范围内优先。增益和淡化时长按原单位映射。形状索引 0、1、2 对应上文列出的顺序。反向开关使用 0 或 1。离散参数在相邻点之间保持前一点的值。偏移、时长和整个包络数组只支持基础值编辑。
- **受信 Python。** 取得 `project.read` 后，可用 `ctx.get_parameter(address, beat=4).value` 读取参数。取得 `project.write` 后，在 `with ctx.transaction() as tx:` 中调用 `tx.edit_clip("keys", "slip", clip="keys:intro", offset_seconds=0.5)`、`tx.edit_media` 或 `tx.set_parameter`。编辑工程无需检查文件的权限。[事件](events.zh.md)会区分引用和实例的变更。

### 音高、时间拉伸与 Warp 锚点

本例将三秒的片段拉伸到 4.5 秒，并将音高降低三个半音。第二步将素材锚点放在片段开始后 2 秒处，最后一步再将它移到 2.25 秒处。用一个 `transaction` 提交这些工程元数据修改，整批修改可一步撤销。先准备素材，才能在原生播放或导出中听到修改效果。

```json
[
  {"op":"edit_clip","action":"update","track":"keys","clip":"keys:intro","pitch_semitones":-3,"stretch_ratio":1.5},
  {"op":"edit_clip","action":"update","track":"keys","clip":"keys:intro","warp_edit":{"action":"add","id":"hit","seconds":2,"source_seconds":1.5}},
  {"op":"edit_clip","action":"update","track":"keys","clip":"keys:intro","warp_edit":{"action":"update","id":"hit","seconds":2.25}}
]
```

- **音高和时长。** 新增、更新或复制媒体片段时，`pitch_semitones` 可按半音小数变调，范围为 −48 到 +48，默认 0，时长不变。`stretch_ratio` 在保持音高的前提下拉伸时间，范围为 1/16 到 16，默认 1。源时长 `duration_seconds` 乘以该比例即为片段查询返回的 `output_seconds`。用 `length` 或 `bars` 指定输出跨度时，引擎将实际经过的秒数除以拉伸比例，算出源时长。时长只能选一种单位。`transpose` 用于 MIDI。
- **坐标。** 每个 `warp` 点有片段内唯一的 `id`、输出秒数 `seconds` 和从播放起点起经过的源秒数 `source_seconds`。反向播放时，两者也都递增。新点必须严格位于隐含的起点和终点之间。引擎在点间线性插值，各段都遵守相同的拉伸比例范围。工程文本可写作 `pitch_semitones -3 stretch_ratio 1.5 warp hit:2.25:1.5,tail:3.5:2`。修改比例会按比例缩放已有锚点的输出时间。淡化时长与增益点保留原有的输出秒数。
- **编辑。** 可整体替换有序的 `warp` 数组，用 `[]` 清空。仅在更新片段时可改用 `warp_edit`，指定一个 ID 和操作。新增时须指定两个坐标，更新时可指定任一坐标或两者，删除时只需 ID。绝对工程拍位 `beat` 可代替 `seconds`。素材源声明了帧数时，绝对源帧 `source_frame` 可代替 `source_seconds`。每个坐标轴只能选一种单位。换算采用本次修改后的片段起点、源偏移、方向和拉伸比例。字段冲突、ID 重复或坐标交叉都会使整批编辑失败。
- **裁剪和切分。** 引擎根据映射确定源边界，为各段的可见区间重新计算拉伸比例。每段都保留原来的锚点 ID，包括窗口外的点。如果裁剪会丢失某段的斜率，引擎会把原边界保存为额外的锚点，分配 `warp_edge1` 这样的新 ID。拉回边缘时即可恢复映射。超出最外侧锚点后沿边缘斜率延伸，直到素材源或工程边界。滑移改变源偏移，保留局部映射。副本和模板也保留这些设置。
- **读取和自动化。** 用 `get_parameter` 或 `set_parameter` 读写 `clip:<uid>:pitch_semitones`、`clip:<uid>:stretch_ratio` 和 `clip:<uid>:warp`。音高还支持以半音为单位的共享曲线。拉伸比例与 Warp 映射决定片段的时间范围，只能编辑基础值。Python 脚本有 `project.write` 权限时可调用 `tx.edit_clip("keys", "update", clip="keys:intro", stretch_ratio=1.5)`。

用 `media_clip … muted true` 将片段静音，同时保留素材和 ARA 引用。用 `track_version id active|inactive "name" [selected clip_id]` 声明[轨道版本](track-versions.zh.md)。只有非当前版本可以指定 `selected clip_id`。在非当前版本的 `clip` 或 `media_clip` 后加 `version id`。冻结行不接受版本后缀。
- **换算。** 有 `project.read` 权限时，`ctx.convert_time(clip="keys:intro", local_seconds=2.25)` 与其他客户端共用 `convert_time`。传入 UID，再从工程位置、`local_seconds`、绝对源秒数 `source_seconds` 或绝对源帧 `source_frame` 中选一项。可取两端边界。这里的 `source_seconds` 从源文件开头算起。响应包含上述坐标及 `source_sample_rate`。未声明帧数时，源帧和源采样率均为 null。请求中的 `sample_rate` 只控制工程帧的换算。

### 预览与提交一批修改

在外层请求中提供当前 `revision`。`edits` 的每个条目填写 `op` 和对应参数，不要在条目中重复填写修订号。同一个编排批次可以包含 `edit_note`、`edit_clip`、`edit_track`、`edit_track_version`、`edit_mix_snapshot`、`edit_modulation`、`edit_vca`、`edit_routing`、`edit_media`、`edit_time_map`、`persist_project_id`、`set_track`、`set_key_map`、`set_midi_chain`、`set_instrument_parts`、`set_parameter`、`edit_automation`、`edit_curves` 和 `set_tempo`。请单独提交[同一插件实例的参数修改](adapters.zh.md)、单条 `edit_plugin_device`、单条 `edit_network` 或单次宏操作（`edit_parameter_macro` 或对宏调用 `set_parameter`）。引擎依次在内存中应用各条修改。若某条无效或发生版本冲突，文件和撤销历史都会保持原样。整批操作未改变文本时，不会新增历史记录。

在示例副本中同时预览一次力度调整和一次声像调整。

```powershell
$snapshot = (& $velto get | ConvertFrom-Json).result
$track = $snapshot.document.project.tracks[0]
$clip = $track.clips[0]
$batch = @{
    revision = $snapshot.revision
    edits = @(
        @{ op = 'edit_note'; action = 'update'; track = $track.id; clip = $clip.uid; note_id = $clip.notes[0].id; velocity = 101 }
        @{ op = 'set_track'; track = $track.id; pan = 0.2 }
    )
} | ConvertTo-Json -Compress -Depth 8
$preview = $batch | & $velto preview_transaction - | ConvertFrom-Json
if (-not $preview.ok) { throw $preview.error }
$preview.result.source
```

确认预览结果后，用 `$batch | & $velto transaction -` 提交相同的请求。两种响应都包含 `revision`、`preview`、`changed`、`count` 和 `status`。预览返回当前版本号，提交改变了文本的修改只递增一次版本号。若两次调用之间文件已变化，请先获取新快照再重试。要给这一步命名，请在 `transaction` 请求的外层加上字符串 `name`，例如 `"name":"Balance the keys phrase"`。

每次请求支持 1 至 8,192 项修改。将同一片段、同一作用范围内按 ID 修改音符的操作连续排列，引擎即可一次处理。暂存过程最多执行 128 轮，累计处理的源码不超过 64 MiB，各轮展开的音符合计不超过 200 万个。

### 实时演奏

如果不希望试听消息进入同一连接上的 MIDI 录制片段，请使用 `source: "velto.audition"`。钢琴卷帘的琴键试听和可选的音符编辑试听均使用这个来源。释放试听音符时沿用按下时的来源、窗口和触发 ID。

保持一条连接到 `/v1` 的 WebSocket，每行作为一条单独的文本消息发送。停止播放时也能演奏。实时音符使用轨道的乐器、静音、独奏、路由、声像、增益和主增益设置。除非[录制后保存](midi-recording.zh.md)，演奏不会改变播放头、选区、工程版本或撤销历史，也不会写入导出的 MIDI 和音频文件。

```jsonl
{"op":"midi_input","action":"note_on","source":"keyboard","window":"main","trigger_id":"press-1","target":"selected_track","note":60,"velocity":100,"channel":1}
{"op":"midi_input","action":"note_off","source":"keyboard","window":"main","trigger_id":"press-1"}
{"op":"midi_input","action":"sustain","source":"keyboard","window":"main","trigger_id":"pedal","targets":["keys","pad"],"channel":1}
{"op":"midi_input","action":"chord","source":"keyboard","window":"main","trigger_id":"press-2","targets":["keys","pad"],"notes":[60,64,67],"velocity":95,"channel":1}
{"op":"midi_input","action":"note_off","source":"keyboard","window":"main","trigger_id":"press-2"}
{"op":"midi_input","action":"note_off","source":"keyboard","window":"main","trigger_id":"pedal"}
{"op":"midi_input","action":"panic","source":"keyboard","window":"main"}
```

每次按下时，发送 `source`、`window`、新的 `trigger_id`、`channel`（1 至 16）和目标。目标二选一，填写 `target` 或非空数组 `targets`。可以使用轨道 ID、`selected_track` 或已连接的 [MIDI 输出端口 ID](midi-ports.zh.md)。引擎只在按下时解析选轨。轨道不存在或解析后目标重复时，整条消息都会被拒绝。响应包含解析后的目标或目标列表、触发 ID、通道、消息参数和 `repeated`。

| 操作 | 附加字段及对实时输入的影响 |
| --- | --- |
| `note_on`、`chord` | `note_on` 使用 `note`，`chord` 使用非空数组 `notes`。音高为 0 至 127 的整数，和弦中不能重复。两者都要提供 `velocity`，取值为 1 至 127。一个触发 ID 即可释放原来所有轨道上的全部音高。 |
| `cc` | 将 `controller` 指定的控制器设为 `value`，两者的取值范围都是 0 至 127。如果提供 `release_value`（0 至 127），松开时会改为该值，否则保持原值。内置乐器用 CC1 控制震音，CC7 控制音量，CC11 控制表情，CC64 控制延音（达到 64 时开启）。其他 CC 会保留数值，暂未映射到声音。 |
| `program_change` | 用 `program`（0 至 127）为之后的实时音符选择音色。0 至 4 依次为正弦波、三角波、锯齿波、方波和噪声。更高的编号使用轨道音色。 |
| `pitch_bend` | 有符号的 `value` 范围为 −8192 至 8191，以 0 为中心，向上和向下各可弯音两个半音。松开时回到中心。 |
| `aftertouch` | 用 `value`（0 至 127）设置通道触后压力。压力越大，增益越高。松开时归零。 |
| `sustain` | 按住延音踏板，松开的音符会持续到踏板抬起。上例中的和弦在释放 `pedal` 时结束。 |

- 控制消息只影响同一连接、输入源、窗口、轨道和通道上的实时声部。播放时，实时 CC1、CC7、CC11、弯音和通道压力会覆盖这些声部对应的曲线值。多个控制同时按住时，最近按下且仍未释放的值生效。松开弯音或压力控制后，恢复上一个仍按住的值或曲线当前值。锁定的 CC 或显式指定的释放值会保留到被替换、紧急停止或断开连接。实时延音和力度由现场演奏决定。单纯监听不会写入自动化。单独发送控制消息不会打开音频设备。
- 释放任何按住的操作时，在原连接上发送 `note_off`，只需附上原来的 `source`、`window` 和 `trigger_id`。这些标识必须是非空白字符串，最长 128 个 UTF-8 字节，不能包含控制字符。重复发送仍按住的 ID 会返回最初的按下信息。响应的 `released` 会统计所有目标上释放的音高或控制器数量，即使踏板仍在延音也计入。重复释放返回零。
- 窗口失焦或关闭时，对该窗口发送 `panic`。省略 `window` 会清空当前连接上该输入源的所有窗口。`panic` 和断连都会清除相应的音符、踏板和持续生效的控制器值。切换工程会清空实时输入。重载时仅保留轨道 ID 仍然存在的目标。
- 所有客户端共享 64 个实时声部和 128 条控制记录。三个音高发往两条轨道时使用六个声部。容量或队列用满时返回 `busy`，整条消息都不生效。释放事件有预留位置。客户端无法发送释放消息时，应关闭演奏专用连接。演奏无需调用 `sync`。

用 `list_actions` 和 `describe_action` 查找对应的 `midi.*` 操作。例如，通过 `execute_action` 调用 `midi.chord` 时，使用相同的参数并省略 `action`。别名 `midi.note` 默认为 `note_on`。这些会话操作使用 `transport.write` 权限。MCP 桥接在每个标准输入输出会话中为直接调用的 `midi_input` 和 MIDI 操作共用一条连接。CLI 也接受 `velto-cli midi.cc` 等操作 ID，但收到一次响应后即关闭连接。持续按键请使用长连接客户端。

如需自动释放音符，可调用 `execute_action`，指定 `id: "midi.play_note"` 和 `arguments: {"note":60,"duration_ms":250}`。CLI 退出后引擎仍负责计时。要提前取消，将返回的 `notes[0].schedule` 作为 `schedule` 传给 `midi.cancel`。调用 `get_context` 并指定 `fields: ["midi","keyboard"]` 可读取以微秒计的引擎时间，以及指定窗口或焦点窗口的键盘层状态。

用 `keyboard.create_layer` 和 `keyboard.bind` 保存本地快捷键。用 `keyboard.activate_layer` 和 `arguments: {"layer":"piano"}` 为单个窗口临时切层。可通过 `execute_action.window` 指定分离窗口。MCP 也通过 `get_keymaps` 和 `set_keymap` 提供[键鼠预设](keymaps.zh.md)接口。限制、错误和示例见[脚本权限与调度](automation.zh.md)。

以下内置动作均无参数。可将它们绑定到快捷键或自定义按钮，通过 `execute_action` 执行，或在受信脚本中用 `ctx.actions.invoke` 调用。脚本需要 `actions.invoke` 和下列相应权限。

- **工作区。** `velto.toggle_arrangement`、`velto.toggle_piano`、`velto.toggle_mixer`、`velto.toggle_steps`、`velto.toggle_browser` 和 `velto.toggle_inspector` 会把后台标签页切到前台，或隐藏已显示的面板，包括分离窗口。已禁用的面板保持禁用。`velto.toggle_draw` 在绘制和选择工具之间切换。`velto.toggle_snap` 重新开启吸附时恢复之前的吸附模式。`velto.zoom_selection` 缩放至所选范围、音符或片段。这些动作需要桌面窗口和 `ui.write`。`velto.deselect` 清除选区，在钢琴卷帘中保持片段打开，在编排中取消片段选择，还需要 `transport.write`。这些动作均不改变工程历史。
- **工程。** `velto.toggle_mute` 和 `velto.toggle_solo` 切换选中轨道的静音或独奏状态。对每个启用相应联动的轨道组，按工程顺序排在最前面的选中成员决定新值。`velto.octave_up` 和 `velto.octave_down` 将所选音符或 MIDI 片段升降 12 个半音。音符选区为空时不会改动整个片段。每批编辑只需撤销一次，任一音高低于 0 或高于 127 时整批失败。脚本需要 `selection.read` 和 `project.write`。未打开桌面时，在 `execute_action` 顶层提供 `revision` 和 `selection`，例如 `{"op":"execute_action","id":"velto.toggle_mute","revision":3,"selection":{"tracks":["keys","pad"]}}`。

### 复制、剪切和粘贴 MIDI 音符

将焦点移到钢琴卷帘后，选择**编辑 → 复制音符**、**剪切音符**或**粘贴音符**。工作区的各窗口共享内存中的音符剪贴板，切换工程时保留，退出工作区后清空。这些动作不会改动系统剪贴板或脚本授权。文本框仍使用原有快捷键。**保存副本**（`velto.copy`）仍用于保存工程文件。

通过 `execute_action` 操作当前聚焦的钢琴卷帘，也可以传入当前 `revision`，用 `selection.track` 和 `selection.clip`（ID 或 UID）指定一个 MIDI 片段实例。调用 `note.copy` 或 `note.cut` 时，在 `selection.note_ids` 中提供 1 至 8,192 个不重复的音符实例 ID。仅指定时间范围无法剪切音符。请求成功后才会返回 `result.clipboard`。复制不改变修订号或历史记录。剪切后请使用新的修订号。

调用 `note.paste` 时，将该对象传给 `arguments.clipboard`。第 1 版仅含 `version` 和 `notes`。每个音符的偏移量 `offset` 和时长 `length` 都以拍为单位。偏移量从最早的起音算起，不能为负，且至少有一个为零。时长必须为正。每个音符还包含卷帘显示的音高 `midi`（0 至 127）和力度 `velocity`（1 至 127）。ID、链接和自动化不会随音符复制。以下示例将两个音符粘贴到已有片段中。使用时请替换修订号、轨道、片段和工程绝对拍位置。

```json
{"op":"execute_action","id":"note.paste","revision":3,"selection":{"track":"keys","clip":"Ripple"},"arguments":{"beat":2,"clipboard":{"version":1,"notes":[{"offset":0,"length":0.5,"midi":60,"velocity":96},{"offset":0.75,"length":0.25,"midi":67,"velocity":84}]}}}
```

最早起音的位置依次取 `arguments.beat`、时间选区起点、播放头位置。粘贴会创建新的音符实例，允许与已有音符重叠并保留原音符。选区只决定起点，所有音符都必须完整落在片段内。剪切和粘贴各自提交一次实例级事务，各可一次撤销。其他片段实例中的音符保持不变。数据无效、修订号过期或磁盘编辑冲突时，整个请求失败。剪切失败会保留工作区剪贴板的原内容。

受信任脚本每次只能调用一个剪贴板动作，须与预览和其他编辑分开执行。三个动作都需要 `actions.invoke`、`selection.read` 和 `project.read`。剪切和粘贴还需要 `project.write`。粘贴回退到播放头位置时还需要 `transport.read`。复制和剪切会在已完成任务的 `clipboard` 字段中返回数据。脚本和 API 客户端显式交换数据，无法读取或替换工作区的音符剪贴板。

### 收集便携工程

默认 `media_mode: "copy"` 会复制外部文件。**软链接**（`symlink`）会将这些原件保留在包外，并要求持续具备读取权限。两种模式都会内嵌冻结音频、录音、合并片段和直接导入的文件，包括保留版本。分享前请先检查这些文件。修复、复制和恢复详见[工程包指南](project-packages.zh.md)。

1. 启动引擎时，用 `--media-dir` 逐个授权原文件所在的目录，包括重新链接或移除引用前的旧版本所在目录。保存源码草稿，选择**文件 → 收集工程**，在已有的本地目录下指定新文件夹。相对路径从当前工程目录算起。不能选择驱动器根目录。
2. 点击**预览**，核对文件列表、目标文件名和素材总字节数。分享前请检查闲置和受保护的内容。Velto 对同一源文件只复制一次，用编号区分同名文件，并保留原始字节。一次最多收集 4,096 个 WAV 或 AIFF 文件，单个文件不超过 256 MiB，总计不超过 1 GiB。另行复制的二进制资源去重后总计不超过 256 MiB。文件缺失、路径未授权、非托管链接、上级目录跳转和资源损坏都会阻止收集。
3. 选择**导出便携文件夹**导出归档目录。请将 `project.velto`、`Media/`、资源索引以及可能存在的链接清单保存在一起。若需要可直接打开的工程，请用**文件 → 保存副本…**并选择新的 `.veltopack`。

新工程保留片段实例、声明的时间范围、音型、曲线和素材的保留版本、保护标记，以及引用的插件组件和控制器状态。素材版本标识随新的相对路径更新，录音标记跟随对应版本。副本不包含插件程序、插件不透明状态内部引用的文件、无关二进制资源、备份快照、会话的撤销与重做栈、设置或权限。当前打开的工程、原件、修订号和历史均保持不变。撤销无法删除新文件夹。

在有收集权限的连接上，用 CLI 或 MCP 调用 `collect_project`，传入当前 `revision` 和文件夹 `path`，例如 `{"revision":7,"path":"Road copy"}`。预览不会写入文件，返回 `created: false`、工程文件路径 `project`、`media_bytes`、`files` 和 `preview_id`。每个文件都列出 `source`、相对路径 `path`、`bytes` 和 SHA-256 指纹 `fingerprint`。在同一请求中加上返回的 `preview_id` 再次调用即可保存。成功后返回 `created: true` 和新的 `project_id`。已有目标不会被覆盖。遇到 `conflict` 时，刷新工程并重新预览。

受信任脚本需要 `actions.invoke`、`project.read`、`media.read`、`plugins.read`、`files.read` 和 `files.write` 权限。单独调用 `ctx.actions.invoke("velto.collect_project", path="Road copy")`，任务完成后读取 `collection`，核对后在另一次运行中传入 `preview_id`。两次调用都必须在脚本预览和事务之外执行。[JavaScript 客户端](javascript.zh.md)使用相同的两次请求。

构建 CLI 和引擎后，运行 `python tools/collect_project_tests.py`，使用临时目录和占位字节验证[隔离的收集流程](../tools/collect_project_tests.py)。

### 工程模板

1. 设置要复用的轨道、音色、路由和混音参数。保存源码草稿，再选择**文件 → 另存为模板**。模板名称就是稳定的模板 ID，可用字母、数字、连字符、下划线和非首尾空格，最长 120 个 UTF-8 字节。保存后，当前文件、版本号和撤销历史均保持不变。
2. 选择**文件 → 从模板新建**，选中模板名称，输入尚未占用的路径，例如 `first.veltopack`。可以使用绝对路径，也可以使用相对于当前工程目录的路径，路径中不能含有 `..` 分量。按 Esc 取消。**文件 → 新建工程**仍可创建空白工程。
3. 再用 `second.veltopack` 重复操作。每个工程包都有新的工程 ID，保留模板中的注释和内部对象 ID。桌面在独立会话中打开新工程，原会话保留撤销历史。

引擎把 `project-<id>.velto-template` 文件存放在当前设置文件旁的 `templates` 目录中。使用不同的设置目录即可隔离模板集合。引擎不会覆盖模板。若名称或目标路径已被占用，请换一个。版本过期、模板缺失或无效、写入失败时，当前工程保持打开。模板文件包含工程文本，引擎另行复制引用的[状态资源](plugin-history.zh.md)。模板不能授予权限或启动脚本。如需初始化，请在创建后另行运行[受信任的初始化动作](automation.zh.md)。 模板不保存素材字节。含在用素材或历史保留素材的工程请用 `pack_project`。

### 自动备份与崩溃恢复

引擎使用预写日志（WAL）和周期性工作区快照恢复未保存的修改，不依赖撤销历史。这些恢复记录不会生成 Git 提交。

若经验证的桌面端提示恢复意外中断的工作区，请先处理该提示。工作区可能包含他人的修改。未经身份验证的客户端无法恢复。若无法核实基准版本，恢复的内容会被隔离。要保留结果，请选择**文件 → 保存副本…**并指定新的 `.veltopack` 路径。各选项见[界面导览](studio.zh.md)。也可以通过独立的自动备份功能恢复副本。

1. 崩溃后，用同一份设置文件打开任意工程。即使工程有语法错误，也能使用**文件 → 从备份恢复**。根据文件名、备份时间和版本号选择一份备份，输入尚未使用的路径（如 `recovered.veltopack`），点击**保存恢复副本**。需要使用时再单独打开副本。恢复会保留当前工程、源码草稿、选区和撤销历史。
2. 调用 API 时，使用 `list_backups` 返回的备份 `id` 和 `get` 返回的**当前会话版本号**。备份中的版本号用来识别保存的版本。相对路径从当前工程目录算起。请选择备份库以外的已有目录。引擎会拒绝原件路径、已存在的文件、上级目录跳转、链接和文件流。版本过期时返回 `conflict`。源码损坏或资源丢失、损坏时不会发布副本。
3. 在**设置 → 备份与历史 → 自动备份**中调整间隔与保留份数，点击**应用备份设置**保存。等效的 `set_settings` 参数为 `{"backups":{"enabled":true,"interval_seconds":300,"keep":10}}`。省略的字段采用这些默认值。间隔可设为 1 至 86400 秒，可保留 1 至 100 份。关闭自动备份后，已有备份仍可使用。

打开工程时，引擎会安排备份首个已保存的有效版本。之后若有改动，间隔到期时备份最新版本。即使工程正文未变，资源池中的闲置版本或保护标记等变化也会触发备份。连续快速编辑产生的中间版本可能没有快照。备份不包含未保存的草稿、会话状态和信任决定。工程或设置文件无效时暂停新增快照。备份失败后，可查看 `get`、`sync` 或 `list_backups` 中的 `backup_error`。引擎会重试，且不会增加撤销步骤。

设置文件为 `settings.json` 时，备份保存在同级的 `settings.backups` 目录中。请完整保留这个目录。每份已发布的备份都包含保存的文本、独立资源清单、闲置版本、保护标记和通过校验的[插件状态资源](plugin-history.zh.md)，包括未知的组件和控制器字节。引擎最后发布元数据，忽略不完整的记录。保留份数按原件路径和已持久化的工程 ID 分别计算。未保存 ID 的工程重启后按路径识别。轮替只在备份成功后移除旧记录和源码文件，保留全部共享资源。恢复不会加载插件或脚本。详见[脚本权限](automation.zh.md)。文本备份不包含素材字节。即使只有历史保留版本需要缺失的素材，恢复也会拒绝生成不完整的包。请为这类工程另存完整包副本。

### 工程文件、MIDI 与音频

通过管理器打开 `.veltopack`。每个工程有自己的会话、选区和撤销历史。相对输出路径以外层工程包所在目录为基准。MIDI 文件使用 `.mid` 或 `.midi`，音频文件使用 `.wav`、`.aiff` 或 `.aif`。请选择未占用的目标路径。

- **仅添加控制事件**位于**文件 → 导入 MIDI**，可在选中轨道的播放头处插入 CC（包括 CC1 调制、CC11 表情和 CC64 延音）、弯音和通道压力。`import_midi_controls` 的目标拍 `beat` 和源文件起始拍 `from_beat` 默认为 0。可用 `channel` 指定 1 至 16 中的一个通道。引擎按通道和目标合并文件中的各轨。若起始拍没有消息，就沿用此前最后一个值。曲线按四分音符对齐，超出工程终点的部分会被截去。同一目标的实例重叠时会拒绝整次编辑。
- **替换编排**调用 `import_midi`，要求至少一个完整音符。每个含音符或控制事件的轨道与通道组合生成独立轨道及覆盖全曲的片段，播放头回到第 0 拍。两种导入都支持按四分音符划分时钟的格式 0 或 1 文件，支持变速和小节边界上的变拍。上限包括 4 MiB、500,000 条消息、100,000 个音符、20,000 个控制事件和 16,384 个时间图变化点。忽略音色切换和设备消息。
- **导出 MIDI** 使用格式 1，每个四分音符 480 个时钟，包含静音轨道。导入的音符沿用 `midi_channel`，未指定时按轨道顺序分配通道，跳过通道 10。每个控制事件使用自身地址中的通道。同一时钟位置先松开音符，再发送控制消息，最后按下音符。CC11 不影响起音力度，只有力度曲线会改变导出的音符力度。速度渐变转成阶跃。连续控制段每个四分音符采样 32 次，最多采样 500,000 次、写出 20,000 个控制事件。MIDI 保存离散消息，再次导入时生成保持型曲线点，原有曲线链接和手柄不保留。
- **导出音频**默认写入立体声 16 位 WAV。每批选择一种格式，可选 [WAV、AIFF、FLAC、MP3、Ogg Vorbis 或 AAC](export-formats.zh.md)。可选的[响度控制](export-loudness.zh.md)按文件分别生效。离线导出无需播放设备，忽略试听用的节拍器和循环。[实时导出](realtime-export.zh.md)需要当前输出和原连接。队列完成前请保持引擎运行。
- **带插件导出。** 若可听路径需要 VST2、VST3、CLAP 或 Audio Unit，请勾选**为每个导出文件单独请求插件授权**，或在本机 CLI 发送带 `request_plugin_hosts: true` 的 `queue_exports`。每个文件的每条插件链都要单独批准，重试时也一样。未请求授权时会拒绝整批导出，`export_wav` 也会被拒绝。导出不复用实时进程或编辑器手势。在**尾音（帧）**中填写帧数或传入 `tail_frames`，即可为每个文件统一追加尾音。默认追加零帧，最多为所选采样率下的 30 秒。所需源轨道含未准备的媒体时无法导出。

### 合并媒体片段

先准备好各个素材，再选择同一轨道上的完整片段。在**检查器 → 媒体片段 → 合并片段**中核对起止拍，填写尚未使用的 WAV 路径，点击**加入合并队列**。在**文件 → 导出音频**中查看进度。成功替换后，除导出文件外，还会自动准备一份包内副本。

```json
{"op":"consolidate","revision":7,"clips":["voice:a","voice:b"],"start":0,"end":8,"path":"takes/joined.wav"}
```

- **选择范围。** 传入不重复的实例 UID 和覆盖所有所选片段的左闭右开拍区间。文件包含间隙、重叠及片段自身的编辑，不包含其他实例、轨道处理、路由、静音、独奏或主增益。片段越过边界、素材离线、处理能力不足、存在未知片段扩展或所选片段绑定了共享曲线时，无法提交。常规事务限制仍然适用。
- **输出。** 采样率可选 44100、48000（默认）或 96000 Hz。新文件为立体声 32 位浮点 WAV，须符合合并输出的 256 MiB 上限。请使用不含 `..` 的新路径。引擎保留原文件及其引用。
- **结果。** 在 `status.exports` 中匹配任务 ID。`completed` 表示已导出外部 WAV。请核对 `consolidation.committed_revision`、`media_id` 和 `clip_uid`，确认片段替换成功。引擎会准备内嵌副本并保留原素材。直连会话会同时保存待写入的改动。受管会话中须另行提交草稿。一次撤销可恢复原放置项。冲突时 WAV 可能已生成，但工程没有改变。请查看 `consolidation.error`，刷新选择并换用新路径。文件发布前可通过 `cancel_export` 取消。
- **受信脚本。** 单独调用 `velto.consolidate`，不能放入预览或事务。需要 `actions.invoke`、`project.read`、`project.write`、`media.read`、`files.read`、`files.write` 和 `exports.write`。脚本任务通过 `export_jobs` 返回任务 ID。[JavaScript 客户端](javascript.zh.md)提供相同操作。

### 冻结和解冻轨道

在符合条件的轨道上选择**检查器 → 冻结轨道**。可在**文件 → 导出音频**查看任务。成功后会自动准备生成的 WAV。直连会话会同时保存工程包及其中其他待保存的编辑。受管会话中须另行提交草稿。即使在符号链接模式下，WAV 也会随包保存。生成的文件无需另行授权目录，读取其他外部素材仍需授权。

```json
{"op":"freeze_track","revision":7,"track":"keys"}
```

- **范围。** 立体声 32 位浮点 WAV 覆盖整个工程，不额外延长尾音。采样率可选 44100、48000（默认）或 96000 Hz，文件上限为 256 MiB。无插入设备的内置乐器轨道只允许音符、增益和声像自动化，须直连主总线，不能有发送或传入路由。[带设备的轨道](hosted-freeze.zh.md)在插入后、推子和主限幅前取样。每次需要启用插件时都须指定 `request_plugin_hosts: true`，逐条批准需要的插件链，包括侧链。默认值为 `false`。
- **提交。** 在 `status.exports` 中查找任务 ID。成功时，`consolidation` 返回 `freeze_track`、原 `clips`、`committed_revision`、`media_id` 和 `clip_uid`。失败或取消会保留原轨道。一次撤销即可恢复原轨道。桌面使用轨名和本地化的冻结后缀标识生成的音频。自动化仍使用返回的 ID 和包内路径。
- **恢复。** 原 `clip` 和 `media_clip` 行改为 `frozen_clip` 和 `frozen_media_clip`，UID 不变。只有 `track.clips` 中生成的 `media_clip` 播放，`track.frozen_clips` 保留原实例和引用。用 `{"frozen":true}` 筛选 `tracks`。即使 WAV 丢失，也可选择**解冻轨道**，或用当前修订号和轨道 ID 调用 `thaw_track`。解冻会一步恢复原片段和设备旁通设置，可撤销。WAV 仍保留在工程包内。
- **受信脚本。** 单独调用 `velto.freeze_track` 或 `velto.thaw_track`，不能放入预览或事务。两者都需要 `actions.invoke`、`project.read` 和 `project.write`。

### 导出对齐的分轨并管理队列

打开**文件 → 导出音频**，选择**完整混音**或**轨道与总线**。指定文件夹，逐个编辑文件名，选择区间和采样率，再点击**加入队列**。要导出两条轨道及其总线，勾选这三个来源即可。即使首个音符出现得较晚，所有文件也从同一工程位置开始。总线中已经包含输入轨，同时播放三个文件可能使输入信号重复叠加。

通过客户端执行同一操作时，请填写当前版本和实际轨道 ID。以下示例假设 `keys` 和 `pad` 汇入 `group`。

```json
{
  "op": "queue_exports",
  "revision": 17,
  "start": 0,
  "end": 16,
  "sample_rate": 48000,
  "outputs": [
    {"source": "keys", "path": "01-keys.wav"},
    {"source": "pad", "path": "02-pad.wav"},
    {"source": "group", "path": "03-group.wav", "through_master": true}
  ]
}
```

- **区间。** 拍数从 0 开始，拍长由拍号分母决定，包含起始拍且不含结束拍。两者均省略时导出整个工程。MP3 支持 44100 和 48000 Hz，其他格式还支持 96000 Hz。引擎按所选采样率分别将起止位置四舍五入到绝对采样帧，保留开头的静音和起点处仍在发声的音符。
- **信号路径。** 省略 `source` 可导出含主输出增益的完整混音。分轨包含所选通道自身的片段和上游输入，以及各自的增益与声像。**通道推子后**（默认）到此为止。**经主输出**（`through_master: true`）还会应用下游总线的增益与声像以及快照中的主输出增益，不混入同级信号或下游通道自身的音源。两种路径均先应用原工程的静音与独奏规则，因此下游静音也会使文件无声。每个分轨独立应用 64 声部上限。
- **顺序与保留期限。** 引擎每次运行一个任务。`priority`（−128 至 127，默认 0）越高越先运行，不中断正在执行的任务。同优先级按提交顺序执行。会话最多保留 128 个任务，空间不足时先移除最早提交且已结束的任务。即使修改或切换工程，任务仍保留原工程版本、文本与混音参数。重启引擎会清空队列。导出操作不改变工程历史。
- **结果。** 用 `jobs` 返回的 ID 匹配 `status.exports[].id`，查看 `state`、已写入帧数 `written`、总帧数 `frames`、路径 `path`、尝试次数 `attempt` 和错误 `error`。仅 `completed` 表示最终文件已生成。`export` 主题会通知每个任务的结束状态。取消运行中的任务时，状态先变为 `cancelling`，随后变为 `cancelled`。`status.export` 简要显示正在处理或最近处理的文件。
- **失败。** 区间无效、ID 未知、版本过期或待处理路径重复会使整个请求被拒绝。磁盘错误或目标文件已存在只会使对应任务失败，其余任务继续。在**重试**中按需修改路径，再点击**重新加入队列**。重试的相对路径从原工程目录解析。已有文件不会被覆盖。

### 写入、冲突与热重载

用 `get` 的 `result.document.file` 核对目标工程包。下例在直连会话中读取工作副本修订号，再将速度改为 132 BPM。要保留改动，请从桌面端保存工程包，或以新修订号调用 `save_package`。

```powershell
$read = & $velto source | ConvertFrom-Json
if (-not $read.ok) { throw $read.error }
if ($read.result.error) { throw $read.result.error }
@{ revision = $read.result.revision; tempo = 132 } |
    ConvertTo-Json -Compress | & $velto set_tempo -
```

- **接口编辑**先读取 `source`，用取得的 `revision` 提交修改。全量编辑也可以先将候选文本传给 `validate`。引擎在写入前校验新文本，并核对磁盘上的原文。遇到 `conflict` 时，重新读取原文，合并其他客户端或外部编辑器的改动后再提交。直接把旧文本配上新版本号可能覆盖他人修改。
- **并发写入。** 所有修改都通过同一个引擎提交。最后一次核对磁盘内容与重命名是两个独立步骤。请勿让其他工具改写私有工作区。若外层文件发生变化，请保留两个版本，参照[工程包恢复](project-packages.zh.md)处理。
- **热重载。** 引擎约每 100 毫秒检查一次私有工作副本内的源码，连续两次读取结果一致后还会复核文件。这样可以识别等长修改和文件替换。读取时去除开头的 UTF-8 BOM，写回修改后的文本时也不带 BOM。外层 `.veltopack` 是二进制归档，切勿向其中写入纯文本。
- **出错后恢复**时，先查看 `document.error`。语法错误会更新 `source`，但 `project` 保留最近一次有效的解析结果，从未成功加载时为 `null`。可以在**源码**中修复草稿，也可以通过 `apply` 或 `replace` 将其改为有效文本。修复前，`set_tempo` 和 `set_track` 会失败。读取失败时，引擎会保留上一次读到的原文，并阻止通过接口写入工程。请先让文件恢复可读，待引擎重新加载后再获取 `source`。
- **会话状态。** 直连客户端共用一份历史。受管会话的撤销和重做记录归工作区所有，保存工程包会保留两个栈。引擎接受工作文本的外部变更（包括读取或语法错误）后，会递增修订号并清空撤销和重做记录。重启后播放位置和选区会重置。可在[工作区历史设置](studio.zh.md)中控制历史保留量。

### 读取撤销或重做结果

调用 `get`，检查 `status.can_undo` 或 `status.can_redo`。在共享工作区中，下一步可能是其他 Actor 的编辑。请传入工作区当前的 `revision`。调用 `undo` 时将 `status.undo_id` 作为 `transaction_id`，调用 `redo` 时使用 `status.redo_id`。除经验证的桌面端外，受管客户端必须传入这个 64 位无符号整数 ID。经验证的桌面端和直连会话可以省略。ID 为 `null` 表示该方向没有可用步骤。若目标变化，请刷新并核对新的步骤，再决定是否继续。

工程历史操作不会修改桌面网格。成功后，下次编辑请使用 `result.revision`。桌面通知会说明已确认的编辑。CLI 和 MCP 客户端可在 `result.history` 中读取相同的详情。

- `id` 标识原编辑，撤销和重做时保持不变。只有重做时 `redo` 才为真。例如，撤销 ID 为 8 的速度修改，可能返回 `{"id":8,"redo":false,"edit":{"operation":"set_tempo","targets":[],"tempo":132.0}}`。其中的速度描述原编辑，要了解还原后的值，请读取工程。
- `edit.operation` 标识编辑类型。`edit.targets` 最多列举四个对象或参数地址。可选字段 `count` 表示批次中的命令数。混合批次可在 `operations` 中按请求顺序列出最多四种不同的操作。可选字段 `start` 和 `end` 表示位置或左闭右开区间，按从 0 开始的工程拍位计。`tempo` 表示每分钟的四分音符数。
- `undo_change` 以 `redo: false` 描述原事务，并将反向操作记为新的工程编辑。用 `list_changes` 查看依赖关系。在[受管会话](collaboration.zh.md)中，撤销和重做需要 `undo` 和 `edit` 权限，当前授权范围须覆盖受影响的内容。这些操作更新工作区，不会发布修改。

如果清理时移除了中间快照，一步操作可能跨越多项编辑，此时 `edit.operation` 可能为 `restore_snapshot`。历史栈为空时会返回 `No history available.`。撤销栈为空时，每按一次撤销快捷键，桌面端都会显示这条提示。同一修订号下，引擎的重复回复不会再次触发提示，直到一次撤销或重做成功。遇到修订冲突时，请先刷新工程，核对下一步操作再重试。

### 撤回单项修改或恢复已保存版本

用 `{}` 调用 `list_transactions`，按 `actor_id` 和 `name` 找到已应用的步骤。若要撤回较早的一步，请将该行的 64 位无符号整数 `id` 作为 `transaction_id` 传给 `revert_transaction`。若要撤回一次 Git 提交，请用 `{}` 调用 `list_commits`，检查提交说明、作者和提交者，将该行的字符串 `id` 作为 `commit` 传给 `revert_commit`。一次提交可能包含多个 Actor 的多笔事务。

1. 传入当前工作区的 `revision` 和 `preview: true`。检查 `diff`、`changed` 和 `conflicts` 中的每一项。每项包含 `id`、当前内容 `current` 和所选修改发生前的原内容 `original`。
2. 对每个冲突，用返回的 ID 原值作为 `resolutions` 的键。值为 `"current"` 表示保留当前内容，`"original"` 表示恢复原内容，也可用 `{"manual":"replacement text"}` 手动提供替换字符串。对于 `project:source` 冲突，选择会作用于整份工程源码。此时选择 `"original"` 可能覆盖后来无关的修改。选好后再次预演，确认 `conflicts` 为空。没有冲突时可省略 `resolutions`。
3. 确认差异符合预期后，沿用修订号、目标和处理方式，改传 `preview: false`。若修订号变化，请重新预演。撤回产生实际修改时，会在草稿中新增一笔事务，已有 Git 提交保持不变。检查草稿后再保存或送审。

下列 WebSocket 消息演示如何处理一个冲突。请替换为实际修订号、事务 ID 和返回的冲突 ID，每次发送一条消息。

```jsonl
{"op":"revert_transaction","revision":19,"transaction_id":12,"preview":true}
{"op":"revert_transaction","revision":19,"transaction_id":12,"preview":true,"resolutions":{"CONFLICT_ID":"original"}}
{"op":"revert_transaction","revision":19,"transaction_id":12,"preview":false,"resolutions":{"CONFLICT_ID":"original"}}
```

**备份一个版本。** 在受管会话中，除了 `can_save`，还要分别核对 `can_tag` 和 `can_restore`。用 `{"name":"before-mix","commit":"COMMIT_ID"}` 调用 `set_snapshot_tag`，其中提交 ID 取自 `list_commits`。为保护已有快照，重复的标签名会被拒绝。请检查该提交的 `tags`。要删除此标签，请显式传入 `{"name":"before-mix","commit":null}`。

**恢复整个版本。** 调用 `restore_snapshot`，将所选提交 ID 作为 `commit`，同时传入当前 `revision` 和 `preview: true`。核对差异并保留待保存的工作后，改传 `preview: false`，即可替换工作区内容。若要从自动备份另存副本，请用备份 ID 和新路径调用 `recover_backup`。

### WebSocket 与 MCP

引擎只监听本机回环接口，默认地址为 `ws://127.0.0.1:47351/v1`。引擎拒绝所有带 `Origin` 请求头的连接，包括浏览器发起的 WebSocket 连接。每个 WebSocket 文本消息承载一个 JSON 对象，如 `{"op":"get"}`。

用 `set_settings` 修改桌面界面语言。命令参数以 `describe` 列出的字段为准，顶层的 `lang` 参数无效。

CLI 每次输出一行 JSON。成功时 `ok` 为 `true`，数据在 `result`。失败时 `ok` 为 `false`，包含 `code` 和 `error`。只有引擎会话返回的错误带 `revision`。参数错误（`cli`）、连接错误（`transport`）和请求解码错误（`bad_request`）都不带这个字段。CLI 失败时退出码非零。

以下固定端口配置适用于普通会话。先启动引擎，再让支持 MCP stdio 的客户端运行 `velto-cli --port 47351 mcp`。以下配置假定你在 `D:\Velto` 运行了 `Start-Velto.ps1 -Port 47351`。请将 `command` 指向引擎同目录的 CLI（上文手动构建时为 `target/debug/velto-cli.exe`），将 `args` 中的端口设为目标工程的端口。

```json
{
  "mcpServers": {
    "velto": {
      "command": "D:/Velto/target/use/velto-cli.exe",
      "args": ["--port", "47351", "mcp"]
    }
  }
}
```

MCP 桥接程序通过标准输入输出逐行收发 JSON-RPC 消息。工具请求要带字符串或整数类型的 `id`，不带 `id` 的通知不会执行工具。`tools/list` 返回引擎提供的操作清单。对于已转发的 `tools/call`，`result.content[0].text` 是完整的 JSON 响应字符串。操作或连接失败时，`result.isError` 为 `true`。调用格式有误时（如缺少工具名），桥接程序会返回 JSON-RPC 错误。这些工具能直接写入工程，请只接入可信客户端。

## 当前限制

- **音频**默认使用内置合成器。使用 [Windows x64 宿主](plugin-host.zh.md)（内置 VST2 和 CLAP，VST3 需可选桥接库）时，可在**检查器 → 插件设备**中对已放置的设备选择**启动插件链…**或**单独启动…**。经验证的桌面启动或重启本机插件时不弹出 Velto 确认框。其他符合条件的本机 GUI 和 CLI 客户端须逐个确认尚未信任的插件。[已保存的信任](plugin-host.zh.md)可用于实时加载和打开编辑器。离线导出仍需单独授权。请将已加载的素材与宿主乐器分轨放置。播放、内部轨道的现场演奏和监听会按需打开所选输出设备。可通过 `status.devices` 和 `status.audio_error` 查看流的详情和错误。
- **[MIDI 端口](midi-ports.zh.md)。** 在**设置 → MIDI 端口与学习**中刷新并连接所需端口。要为其他客户端共享指定端口，可在启动时使用 `-MidiPorts`。可用 `list_midi_ports`、`connect_midi_port`、`read_midi_events` 和 `disconnect_midi_port` 管理连接。经验证的桌面端还可用 `remember_midi_input` 保存输入路由。
- **[物理路由](physical-routing.zh.md)。** 选择具名设备并按顺序指定从 1 开始的通道。`bus_outputs` 按工程和轨道分配独占输出通道。收到首次播放成功的回复后，检查 `status.devices.active_bus_outputs`。列表为空时可能省略该字段。未分配通道保持静音。断线后请核对路由并手动重新待录。
- **[MIDI 学习](midi-ports.zh.md)**位于**设置 → MIDI 端口与学习**，可将音符和 CC 映射到动作，也可将 CC 映射到轨道增益和声像。使用 `get_settings` 和 `set_settings` 读取和替换 `desktop.midi_bindings`。映射不会授予设备访问权限。
- **工程文本**上限为单文件 4 MiB，单行 16 KiB。工程最多包含 1,024 条轨道、20,000 个片段。音型中的源音符和编排展开后的音符各自最多 100,000 个。
- **持久化**涵盖工程原文、引用的资源、自动备份和本机设置。会话状态保存在内存中。如上文所述，外部写入仍可能与最终的文件替换发生冲突。

## 测试

在仓库根目录运行单元测试和端到端测试。后者需要 Python 3.10 或更新版本，只使用标准库。测试会从 Cargo 的调试输出目录（默认为 `target/debug`）启动引擎、CLI 和 MCP 桥接程序，使用临时工程、独立设置文件和空闲端口。

```powershell
cargo test --workspace --locked
cargo build --workspace --locked
python .\tools\e2e.py --gui
```

端到端测试检查工具清单、跨客户端读写、配置持久化、外部保存、语法错误恢复、版本冲突、撤销重做和播放状态同步。`--gui` 还会在内存中渲染 egui 界面，点击语言选项并从操作面板执行定位，随后从 MCP 核对结果。

构建后，运行 `python .\tools\e2e.py --no-audio --gui` 可检查设置、脚本、事务和快捷键，跳过播放和渲染。测试将 egui 捕获的键盘消息通过 WebSocket 发送给只接收输入的引擎，检查切层、换轨、松键和断线清理，全程不打开音频设备。另可单独使用 `--events-only` 检查[事件订阅](events.zh.md)。

运行 `python .\tools\resource_tests.py` 可在临时工程中验证资源保留。测试通过 CLI 和 MCP 撤销、重做共享音型，在不改工程正文的情况下切换保护标记，再将两个版本分别恢复成独立工程。重新打开副本后，测试会核对能否按原 ID 复用音型，以及素材引用是否仍指向同一个外部文件。测试不打开音频设备，也不执行资源清理。

要单独对素材和共享曲线进行无声检查，在仓库根目录运行以下命令。省略 `--gui` 可只检查 CLI 和 MCP。脚本为每个会话启动独立引擎，使用随机回环端口。它不接受工程路径，只清理自己在临时目录中创建的数据，各临时工程使用独立设置。

```powershell
cargo build --locked -j 1 -p velto-engine -p velto
python .\tools\resource_pool_tests.py --gui
```

- 撤销和重做创建操作，逐个移除两个实例，再检查旧历史被挤出、工程重新打开后，两个内容版本是否都保留。按 ID 复用旧版本。
- 拒绝已被取代、已过期或已用过的预览。单独确认后才能移除列出的撤销和重做状态，随后撤销一项无关编辑。检查保护标记、未完成及可恢复的备份，并逐字节核对交错曲线声明周围的内容。外部文件只用作测试标记。
- 加上 `--gui` 后，测试会模拟点击资源管理器，查看并取消清理预览，复用保留的素材引用并查找新实例。CLI 核对实例，MCP 撤销复用。
