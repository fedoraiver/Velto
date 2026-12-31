# 工程历史中的插件状态

[English](plugin-history.md) | 中文

移动片段、编辑插件、调整轨道增益的操作按发生顺序撤销，所有客户端共享这一顺序。[会话](../engine/src/session.rs)最多保留 20 份先前有效的工程文本。编辑插件只需替换文本中的短引用。重启后保留磁盘上的当前状态，历史从头开始记录。

## 在检查器中管理设备

选择轨道，打开**检查器 → 插件设备 → 添加插件**。可以选择**设置 → 插件**中已查找到的处理器，选择格式并输入对应的处理器 ID 创建离线占位设备，或放置已知处理器类的现有状态。打开列表不会启动查找、扫描模块、加载代码或打开编辑器。只有运行中的宿主才会为其实例设置 `load_authorized`。

使用[启动脚本](guide.zh.md)或 `velto-engine --desktop`，由引擎启动桌面端并验证其身份。直接在这个桌面端[查找插件或执行原生扫描](plugin-discovery.zh.md)、[启动或重启实时宿主](plugin-host.zh.md)、打开原生编辑器时，Velto 不会弹出确认框。Windows 或插件厂商仍可能要求授权。原生扫描和实时宿主会以你的 Windows 账户权限运行插件代码。使用插件离线导出仍需单独授权。

下面的顶层命令将实例 `fx` 放在轨道 `keys` 的插入位 `input` 上。请在该轨道内声明 `insert input 0`。最后两个字段分别是模块 SHA-256 指纹（`-` 表示未固定）和 `on` 或 `bypass`。可另用同一实例 ID 的 `plugin_state` 引用状态流。新设备在首次保存快照前没有状态格式版本。

```text
plugin_device fx keys input vst3 0123456789ABCDEF0123456789ABCDEF - on
```

调用 `list_plugin_devices` 可取得 `project_id`、`revision`、按顺序排列的设备 `devices`、未放置的状态 `unplaced` 和预设 `presets`。实例 ID 在工程内保持稳定。格式和类共同标识处理器类型，指纹固定模块的某次构建。即使构建匹配，状态仍为 `unauthorized`。其他状态包括 `unknown`、`missing`、`unpinned` 和 `fingerprint_mismatch`。显式绑定离线适配器只会影响 `bound`。每个保留快照都有独立的内容版本，与状态格式版本和工程修订号分开。

```json
{"op":"edit_plugin_device","revision":42,"action":"add","track":"keys","new_instance":"fx","class_id":"0123456789ABCDEF0123456789ABCDEF"}
```

- `add` 接收轨道、类 ID 和可选的指纹。`place` 还需指定未放置的现有 `instance`。已有适配器绑定时，类和指纹须与其一致。对 `add`、`place` 和 `replace`，`format` 默认为 `vst3`。使用 CLAP 时请传入 `"format":"clap"`，并将原始 `cid` 填入 `class_id`。工程会写入类似 `plugin_device fx keys input clap "org.example.Echo" - on` 的声明。状态键为 `clap_` 加上原始 UTF-8 ID 的 SHA-256 小写十六进制摘要。版本 1 仅使用组件状态流。新 VST3 状态流的插件 ID 采用 `vst3_<大写类 ID>`。
- 对于 VST2，传入 `"format":"vst2"`，将扫描得到的 `cid` 填入 `class_id`。Velto 接受除 `00000000` 之外的 8 位十六进制数，并将小写字母规范为大写。例如，`plugin_device fx keys input vst2 ABCD0001 - on` 未固定模块，托管时需另行提供匹配的 DLL 指纹。其 `plugin_id` 为 `vst2_ABCD0001`。即使尚未放置，`vst2_` 状态也必须使用有效 ID、版本 1 和单路组件数据流，不能包含控制器数据流。VST3 适配器不能绑定该状态。 若设备声明为 `-`，请先在设备声明中固定匹配指纹，例如调用 `edit_plugin_device` 并传 `action: "replace"`。`control_plugin_host` 不接受指纹参数。
- `move` 接收目标轨道或从零开始的插入位序号，计数包括所有插入位。省略序号时移到末尾。已有侧链会随设备移动，即使目标轨道已有同名插入位也能保留关联。若产生路由环，整次编辑失败。执行 `delete` 前请先断开传入的侧链。删除设备或跨轨移动前还需断开辅助输出发送。在原轨道内调整顺序会保留这些取出点。
- `copy` 共享不可变的状态字节，包括未知格式。`replace` 保留插入位和路由，用指定的类创建新实例。执行 `add`、`copy` 或 `replace` 时，可传入全新的 `new_instance`，也可从返回结果读取自动生成的 `instance_id`。副本和替换后的实例都不会继承绑定。
- `add`、`place`、`copy` 和 `replace` 可在固定了指纹的设备声明正上方写入 `// velto-plugin` 注释。目录中的格式、类和指纹须明确匹配。注释同时记录实例、身份、名称、厂商和用途，只供显示。给已固定指纹的旧设备补注释时，请替换示例中的版本与实例并发送 `{"op":"edit_plugin_device","revision":42,"action":"annotate","instance":"fx"}`。没有匹配项时返回 `invalid`。重复补入相同注释不会改变历史。浏览工程不会生成注释。
- `bypass` 接收布尔值 `bypassed`。**状态预设**列出快照哈希。保护快照后，即使无人使用也可保留。使用操作 `preset`，在 `preset` 字段传入资源 ID，即可调用已保存的状态流。已有状态的设备要求插件 ID 和状态格式版本均匹配。`add` 和 `replace` 使用初始快照时，插件 ID 须与类匹配。
- 每次写入使用最新 `revision`，每次变更进入共享撤销历史。单个 `edit_plugin_device` 也可在事务中预览或提交。脚本读取 `ctx.project.plugin_devices` 需要 `project.read` 和 `plugins.read`。调用 `tx.edit_plugin_device(action, **fields)` 需要 `project.write` 和 `plugins.write`。参数写入请单独提交事务。

## 原生编辑器请求

打开窗口前，请先启动 [VST2、VST3 或 CLAP 工作进程](plugin-host.zh.md)，然后检查 `editor_supported`。VST2 和 CLAP 窗口自行处理快捷键，需显式保存状态。没有运行中的实例时，[编辑器命令](../engine/src/session/plugin_editor.rs)返回 `denied`。若需编辑模拟状态，可显式绑定[离线适配器](adapters.zh.md)后使用**参数**。离线撤销成功不能证明原生插件可以恢复。

接入宿主后，刷新**插件设备**。`list_plugin_devices` 的 `editors` 映射仅为支持原生编辑器的运行中实例（`list_plugin_hosts` 中为 `editor_supported: true`）列出 `generation`、`editor_open`、`editor_focused`、`text_input`、`pending` 和 `error`。GUI 或 CLI 可将当前 `revision`、`instance`、`generation` 和 `action` 传给 `control_plugin_editor`。通过 CLI 或单独启动的 GUI 启动或重启宿主、打开编辑器时，每次仍需在本机确认。客户端标签和已保存的设置都不能跳过确认。MCP 和脚本无法启动宿主或控制其窗口。

- `open` 只针对一个运行中的实例。打开窗口前，引擎会重新核对工程、模块、类、指纹、实例和宿主代次。等待批准时修订号变化会使请求失效。工作进程开始开窗后，仍可进行无关的工程编辑。返回时，原实例及对应的宿主代次必须仍然有效。若在开窗途中取消，窗口会在创建完成后关闭。即使没有弹窗，`pending: true` 也表示请求仍在处理中。请刷新查看 `editor_open` 和 `error`。
- `focus` 聚焦已打开的窗口。`close` 取消待处理的请求或关闭窗口。启用 VST3 自动保存后，从 Velto 关闭窗口会先检查状态变化。宿主负责窗口、各显示器的缩放、尺寸协商和资源释放。API 不传递原生句柄。
- 从已验证身份的桌面端直接打开 VST3 编辑器，窗口会沿用桌面端的**撤销**和**重做**快捷键，无需再次确认。该桌面端保持连接时，若由 CLI 或单独启动的 GUI 请求打开窗口，Velto 会另行询问是否为该窗口启用快捷键，直至窗口关闭。拒绝后仍可使用编辑器。快捷键只在 Velto 外框本身获得焦点时生效。插件控件、文本框、菜单和弹窗自行处理输入。单独启动的 GUI、CLI 和脚本都无法提供映射或上报按键。

在**设置 → 键盘与鼠标**中修改 `velto.undo` 和 `velto.redo`。桌面端按 `panel == plugin_editor` 和窗口 `plugin.<instance>.<generation>` 解析当前的 `key`、`command` 和 `when`。清空绑定即可禁用快捷键。只有当前可用的按下动作会生效。外框支持最多 64 条序列，每条含一至八步，可使用字母、数字、导航键和功能键。不支持的序列、按住和释放动作不会生效。按 Escape、续键不匹配、两步间隔达到两秒、焦点改变或映射更新时，组合键会取消。

[专用通道](../engine/src/session/plugin_editor/bindings.rs)将有效绑定送到宿主。窗口在本地匹配，只返回完整匹配的标识。引擎复核映射和修订号后，在同一份工程历史上执行一次 `undo` 或 `redo`。关闭桌面端、宿主断开或切换工程都会终止授权。公开快照不包含按键输入。验证使用模拟事件和无声工作进程，尚未验证真实插件的行为。

## 保存原生编辑

在 `list_plugin_hosts` 中查看实例。对于 VST3，若 `state_history: "notified_gestures"`，针对同一参数的一组完整 `beginEdit` / `performEdit` / `endEdit` 通知可产生一步撤销记录。中间值、未变化的快照、播放与恢复都不会增加记录。停止前，请检查新修订号和 `list_plugin_devices` 中该实例的预设。宿主无法自动区分插件未上报的各次编辑。

若 VST2 或 CLAP 实例报告 `state_history: "explicit_capture"`，或 VST3 插件未上报编辑，请在本次编辑结束后、下一次编辑前，到**检查器 → 插件设备**点击**保存插件状态**。运行中的实例须报告 `can_save_state: true`。本机 GUI 或 CLI 也可调用 `control_plugin_host`，传入 `action: "save_state"` 以及当前的 `revision`、`instance` 和 `generation`。此操作不会打开窗口或授权新的宿主。工作进程会两次读取运行实例的状态并核对字节。对于 VST3，还会在独立实例上验证快照。若手势仍在进行，请等到结束后再保存。若状态流校验失败，插件组将停用，已保存的工程和历史位置保持不变。

首次保存引用或快照发生变化时，只会增加一步撤销记录。两次保存之间的多次编辑会合为一步。重复保存同一引用会保留重做历史。如需单独撤销两次未上报的修改，请在每次修改后分别保存。

VST2 使用单路组件数据流，最多 64 MiB。对于声明支持数据块的插件，`V2C1` 保存整个音色库的数据块。其他插件使用 `V2P1` 记录当前选中的程序（如有）和归一化参数值，无法保留这些值以外的私有数据。音色库读取失败时不会改用参数快照。停止宿主前，请核对保存的引用和修订号。

### 自动检查已打开的 VST3 编辑器

在**检查器 → 插件设备**中打开编辑器，选择**失焦或关闭时自动保存…**。即使在已验证身份的桌面端，启用此功能也需在本机为当前窗口单独确认。此选项默认关闭，关闭窗口或停止宿主后授权失效。选择**关闭自动保存**会保留编辑器窗口。仍可随时手动保存。

本机 GUI 或 CLI 可对 `can_auto_save: true` 的实例请求同样的确认。使用 `disable_auto_save` 可取消请求或关闭自动保存。在 `list_plugin_devices.editors[instance]` 中查看 `auto_save_pending`、`auto_save` 和 `error`。待确认的请求不授予任何权限。MCP 和脚本无法启用此功能。

```json
{"op":"control_plugin_editor","revision":42,"instance":"fx","generation":7,"action":"enable_auto_save"}
```

引擎利用已有的窗口状态，在检测到窗口失焦时，以及执行**关闭编辑器**或 `close` 前，各检查一次两路状态流，不会持续轮询插件状态。自上次校验快照以来的变化合为一步撤销记录。若状态与已保存的快照一致，或尚未保存且与启动时一致，修订号和重做历史均保持不变。关闭后请查看返回的修订号。

短暂失焦可能无法被检测到。直接关闭原生窗口或停止宿主可能跳过最后一次检查。如果窗口已关闭，请在宿主仍运行时使用**保存插件状态**。在 `list_plugin_hosts` 的实例或插件设备的编辑器条目中查看 `auto_save_error`。手势未完成时无法检查，从 Velto 发起的关闭操作也会暂停。请在结束编辑后重试。若状态流校验失败，插件组会停用，错误会记录在 `list_plugin_hosts.error`。这两种失败都不会推进历史。

### 校验与恢复

对于 VST3，工作进程在独立实例上核对组件数据流和可选的控制器数据流。对于插件已上报的手势，还会校验最终归一化数值。序列化在工作进程的控制线程上执行。引擎检查已获授权的代次、放置位置、实例、状态格式、先前引用和数据流摘要，通过 `edit_plugin_parameter` 使用的同一[资源池](guide.zh.md)保存。捕获原生状态不会授予新的参数访问权限。手势重叠、处理器尚未反映最终值或回读失败都可能导致无法安全提交。

对运行中的实例执行撤销和重做时，引擎会先校验当前状态，再抑制通知并恢复目标字节。撤销首次捕获时，可以恢复会话保留的初始状态，[重启](plugin-host.zh.md)后也可恢复。若运行中的实例恢复失败，引擎会停用受影响的插件组，保留已保存的工程和历史位置。请查看 `list_plugin_hosts.error`，再离线重试这一步。

插件组发生故障后，请查看 `list_plugin_hosts` 中的 `failed[].restartable`。即使从已验证身份的桌面端直接重启，引擎仍会核对故障代次、原有设备和检查点。[无声工作进程测试](../engine/src/session/plugin_host/state_tests.rs)使用专用模拟实例，编译时排除了原生加载器和处理线程。尚未测试真实插件。

## 引用与恢复

[工程格式](guide.zh.md)允许在文件头之后、`finish` 之前加入以下顶层声明。

```text
plugin_state instance plugin version component [controller]
```

- `instance` 是工程内唯一且稳定的实例 ID，`plugin` 标识插件实现。两者都遵循通用标识符规则。同一插件的两个实例可以共用相同的字节，各自保留不同的 ID。`version` 是状态格式版本，取非零的 32 位无符号整数。所有编辑仍按工程修订号排序。
- 每个数据流使用 `sha256:<byte count>:<64 lowercase hex digits>`。字节数用规范十进制表示，范围为 0 到 64 MiB。[资源存储模块](../engine/src/plugin_state/resources.rs)将摘要解析为包内工作区中与内部文本 `project.velto` 同级的 `.velto-resources/<digest>.blob`。VST3 的控制器数据流可以缺省，也可以为空。VST2 和 CLAP 省略该数据流。引擎保留已存储数据流中的未知字节。
- 打开 `.veltopack` 时会[校验包内容](../engine/src/package.rs)，包括引用的二进制文件，但不会加载插件。必需的二进制文件缺失或损坏时，工程包无法打开。单独解析内部文本时只读取引用。若已打开的会话中有资源丢失，引擎会保留占位，仍可进行无关的文本编辑。请在预期摘要对应的位置恢复原始字节，再重试受影响的编辑或历史操作。长度或摘要不符会导致读取失败。引擎拒绝资源目录和二进制文件路径上的符号链接及 Windows 重解析点。
- 要创建可打开的工程副本，请指定新的 `.veltopack` 路径，预览并确认 [`pack_project`](../engine/src/session/pack.rs)。包中包含[工程资源池](guide.zh.md)，包括闲置版本和保护标记。`collect_project` 用于导出归档目录。该目录及其中的内部文本 `project.velto` 均不能作为工程打开。
- `save_template` 和自动备份会保留资源池。即使工程 ID 相同，各个模板和 `.velto-backup` 文件也按文件名使用独立清单。`new_from_template` 和 [`recover_backup`](../engine/src/session/backups.rs) 都会创建新的 `.veltopack`，不会覆盖已有文件。[跨目录复制资源](../engine/src/resource_pool.rs)时，去重后的二进制文件总计最多 256 MiB。复制失败时不会发布目标文件。
- 同一目录内的内部文档共享不可变的二进制文件。撤销、重做、淘汰旧历史或在撤销后重新编辑都会保留资源。引擎先将不可变数据写入磁盘，再原子替换资源清单，最后替换工程正文。替换正文失败时可能留下闲置资源，当前版本仍由原正文决定，历史位置保持不变。其他文档、备份或模板可能仍在引用这些文件，因此引擎不会自动清理目录。

## 受信任的适配器接口

[控制线程接口](../engine/src/session/plugin_history.rs)接收当前修订号和包含实例 ID、插件 ID、预期版本的 `Target`。任一项不匹配时，操作会在调用适配器之前失败。

1. `insert_plugin_state` 记录初始 `Snapshot`。`plugin_snapshot` 按需读取并校验引用的数据流。`attach_plugin` 将状态恢复到明确提供的适配器中，不增加历史记录。新会话不会继承绑定。接受有效的外部重载会清除绑定。恢复已删除的声明时，实例也保持未绑定状态。
2. `edit_plugin_state` 对照已保存的字节检查当前捕获结果，将一份独立副本交给编辑闭包。闭包可同时修改多个字段和两个数据流。出错时丢弃副本。字节相同时，修订号、历史和重做可用性均保持不变。
3. `Adapter::stage` 在隔离的实例中恢复状态并抑制通知。`capture` 必须逐字节返回预期结果。引擎校验资源，并在替换工程文件前复查原文件。替换成功后才安装准备好的实例并推进历史。失败时保留原实例和历史位置。
4. 任一客户端都可携带最新修订号发送 `undo` 或 `redo`。变更的状态经过同样的校验和准备流程。恢复只移动一次已有的历史记录。撤销后发生实际编辑时，引擎会清空重做记录。

修订号过期、工程被外部改写或当前实例捕获结果与已保存状态不一致时，引擎返回 `conflict`。资源完好但实例尚未绑定时，编辑会返回 `denied`。资源缺失或损坏时返回 `io`。标识符无效、版本不兼容或适配器回读失败时返回 `invalid`。

源文本、模板和恢复数据都不会授予信任。客户端可以通过 `source` 查看引用。工程有效时，`apply` 和 `replace` 不能加入或改写状态引用。显式删除声明会保留原始字节。客户端命令和脚本事务都无法提供资源路径、读取原始状态或绑定适配器。真实插件加载、编辑器回调和音频处理不在此接口范围内。

[离线参数示例](adapters.zh.md)在本地启动时显式绑定实例，复用这两份状态流。一次同实例参数事务在同一份私有快照上暂存全部编辑，验证回读结果后发布一次工程变更。预览只校验提案，不保存，也不替换当前实例。

## 无声验收测试

[会话测试](../engine/src/session/plugin_history/tests.rs)依次移动 MIDI 片段、绘制模拟 LFO 曲线、修改模拟 EQ 数值、调整轨道增益、在一次事务内重排模块并修改控制器选中项，最后切换预设。两个客户端连接交替执行撤销（第 6 步到第 1 步）和重做（第 1 步到第 6 步）。每一步都检查标识符、位置、增益、两个实例、工程文件、修订号和历史可用性。
