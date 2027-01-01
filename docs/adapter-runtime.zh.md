# 运行已注册的离线适配器

[English](adapter-runtime.md) | 中文

可用这台[虚构设备](../examples/adapters/controls/Controls.veltopack)试用[用户编写的映射](../examples/adapters/controls/handler.py)，无需原生模块、MIDI 端口或厂商程序。只有本机操作者能运行处理器。引擎通过现有的[参数和历史操作](plugin-history.zh.md)使用固定映射。

## 检查并运行

在仓库根目录打开 PowerShell，使用 Python 3.10 或更高版本和[已构建的可执行文件](guide.zh.md)。选择一个空闲的回环端口。私有存储目录和输出文件都应放在工程及收到的包之外。

```powershell
$demo = (New-Item -ItemType Directory -Path (Join-Path $env:TEMP "Velto-$([guid]::NewGuid())")).FullName
$tool = '.\tools\adapters.py'
$store = Join-Path $demo 'store'
$plan = Join-Path $demo 'plan.json'
$project = Join-Path $demo 'Controls.veltopack'
Copy-Item -LiteralPath '.\examples\adapters\controls\Controls.veltopack' -Destination $project
$work = '.\examples\adapters\controls'
$manifest = Join-Path $work 'adapter.json'
$preset = Join-Path $work 'preset.json'
$review = python -I -S $tool inspect $manifest | ConvertFrom-Json
$review | ConvertTo-Json -Depth 10
Get-Content (Join-Path $work 'handler.py'), $preset
```

批准之前，请先检查清单、处理器和预设。[注册](adapters.zh.md)时会保存已检查的源码。单独运行 `run` 时，必须再次提供相同的清单 SHA-256 和完全一致的权限，未申请窗口字段时应省略 `windows.control`。每个模拟厂商 API 都要逐名批准。使用预设字段时，指定一个本地普通文件及其 SHA-256。版本 1 只从不超过 16 KiB 的 JSON 对象中导入已声明的整数字段。映射文件包含这些值和摘要，不包含输入路径，也不允许写入预设文件。

```powershell
$grants = @('--approve', $review.sha256, '--allow', 'code.run', '--allow', 'plugins.load', '--allow', 'files.read')
python -I -S $tool --root $store register $manifest @grants
$target = @('--format', 'vst3', '--class-id', $review.manifest.target.class_id, '--version', '2.0.0', '--instance-id', 'synth')
$hash = (Get-FileHash -LiteralPath $preset -Algorithm SHA256).Hash.ToLowerInvariant()
$run = python -I -S $tool --root $store run @target @grants --vendor voiceCount --preset $preset --preset-sha256 $hash --output $plan | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw 'Mapping failed' }
.\target\debug\velto-engine.exe $project --settings (Join-Path $demo 'settings.json') --port 47833 --adapter-runtime $store $plan $run.sha256
```

最后一条命令在启动时绑定一个实例。请直接使用本机成功运行后返回的摘要。下载的映射文件随附的摘要不能证明其可信。每次运行都要使用新的输出文件名。切勿让工程、布局、脚本或 MCP 客户端控制这些启动参数。

## 试用控件

在仓库根目录另开一个终端，检查映射并修改 CC 11。初始存储值为 17，示例将其读作 110。写入 12 后，存储值变为 115。模拟设备不会向外发送 MIDI 消息。

```powershell
$velto = '.\target\debug\velto-cli.exe'
'{"entity":"parameters","filter":{"instance_id":"synth"}}' | & $velto --port 47833 query -
$read = '{"address":"plugin:synth:expression"}' | & $velto --port 47833 get_parameter - | ConvertFrom-Json
$edit = @{revision=$read.result.revision; address='plugin:synth:expression'; value=12}
$edit | ConvertTo-Json | & $velto --port 47833 set_parameter -
```

- `level` 读取标准化的 ParamID 42，通过 `macro.level` 写入。描述符用 `provider` 和 `source` 标明读取来源，另用 `write_source` 标明写入来源。两个端点必须属于设备的同一个控件槽位。写入失败后不会改走其他路径。
- `brightness` 是标准化的 Macro。`voices` 使用模拟的 `voiceCount` 端点。`program` 是只读预设值。映射不授予设备、原生代码、私有状态编解码器、实时自动化或窗口访问权限。
- GUI、CLI、MCP 和[已授权动作](automation.zh.md)使用相同的地址。批量操作时，使用 `preview_transaction` 或 `transaction`，指定同一个实例和修订号。引擎验证独立快照和回读结果后，才将有变化的事务记为一步历史。这个示例无法证明真实插件支持撤销。

## 试用可访问的滑块

[离线编辑器](../examples/adapters/editor/Editor.veltopack)有一个标准混合量控件和两个归一化滑块。Velto 在内存中管理模拟可访问性树，既不会打开原生编辑器，也不会访问系统窗口、输入、屏幕截图或命令行环境。请使用新目录，先检查源码和字段 ID，再批准示例。

```powershell
$demo = (New-Item -ItemType Directory -Path (Join-Path $env:TEMP "Velto-$([guid]::NewGuid())")).FullName
$store = Join-Path $demo 'store'
$plan = Join-Path $demo 'plan.json'
$project = Join-Path $demo 'Editor.veltopack'
Copy-Item -LiteralPath '.\examples\adapters\editor\Editor.veltopack' -Destination $project
$work = '.\examples\adapters\editor'
$tool = '.\tools\adapters.py'
$manifest = Join-Path $work 'adapter.json'
$review = python -I -S $tool inspect $manifest | ConvertFrom-Json
$review | ConvertTo-Json -Depth 10
Get-Content (Join-Path $work 'handler.py')
$grants = @('--approve', $review.sha256, '--allow', 'code.run', '--allow', 'plugins.load', '--allow', 'windows.control')
python -I -S $tool --root $store register $manifest @grants
$target = @('--format', 'vst3', '--class-id', $review.manifest.target.class_id, '--version', '1.0.0', '--instance-id', 'fx')
$run = python -I -S $tool --root $store run @target @grants --window depth read-write --window width read --output $plan | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw 'Mapping failed' }
$run.windows
.\target\debug\velto-engine.exe $project --settings (Join-Path $demo 'settings.json') --port 47834 --adapter-runtime $store $plan $run.sha256 --adapter-editor fx
```

在另一个终端中查询已批准的实例，原样使用返回的地址。新编辑器使用新的代次，之前保存的窗口字段地址会失效。

```powershell
$velto = '.\target\debug\velto-cli.exe'
$page = '{"entity":"parameters","filter":{"instance_id":"fx"}}' | & $velto --port 47834 query - | ConvertFrom-Json
$depth = $page.result.items | Where-Object source -eq 'depthSlider'
@{revision=$page.result.revision; address=$depth.address; value=0.625} | ConvertTo-Json | & $velto --port 47834 set_parameter -
```

- 注册时请批准完整清单。执行 `run` 时，按 ID 逐个申请 `window` 字段的 `read` 或 `read-write` 权限。如需跳过所有窗口字段，这一步应同时省略 `--window` 和 `--allow windows.control`，启动时也要省略 `--adapter-editor`。处理器只会收到申请过的窗口字段 ID，无法更换可访问控件 ID。
- `--adapter-editor fx` 单独批准前一个已固定摘要的映射和对应已放置实例的编辑器。GUI、CLI 和 MCP 共享本机授权。[脚本动作](automation.zh.md)除了通常所需的工程和插件权限，还需要 `windows.control`。工程、面板、处理器和动作都无法批准编辑器。
- 示例仅支持指定的类和确切版本。每次读写都会核对代次、实例、可访问控件 ID 的唯一性、所属编辑器、启用状态、范围值接口和槽位。有变更的事务在独立副本上通过回读后只计入一次历史。回读失败时丢弃候选状态。编辑器不可用或布局不受支持时，只保留标准字段的只读访问，`fallback` 为 `editor_unavailable`。过期地址不会转向其他字段。停止引擎即可结束授权。

## 映射共享乐器的声部参数

[双声部示例](../examples/adapters/host-parts.json)映射同一个虚构实例上的两个连续 VST3 参数。ParamID 42 控制 `piano.level`，对应 MIDI 通道 7 和立体声输出 1。ParamID 43 控制 `bass.level`，对应通道 1 和输出 2。两者的显示范围都是 0 到 100%。[Windows x64 测试](../engine/src/session/plugin_history/parameters/tests/hosted.rs)在临时存储目录中注册示例，通过 IPC 访问模拟控制器，不加载插件。

自定义映射时，请按[宿主适配器的步骤](adapters.zh.md)操作，使用新的存储目录、实际插件标识和已核实的 ParamID。使用不含处理器和键位映射的声明式清单。为每个声部专属的 `vst3` 字段添加 `part`，其中的 `id`、`midi_channel` 和 `output` 必须与[工程](guide.zh.md)中所绑定实例的声部一致。通道和输出编号均为 1 到 16。不同声部必须使用不同的 MIDI 通道和不同的输出。每个字段都需要独立的 ParamID，同一声部可有多个控件。将映射字段的 `automatable` 和 `realtime` 都设为 `false`。

使用 `plugins.load` 注册自己的 VST3 映射，通过 `--adapter-host` 固定完整匹配结果，然后单独启动[宿主](plugin-host.zh.md)。直接在 `velto-engine --desktop` 启动的桌面端操作时，Velto 不会弹出确认框。在 Windows x64 上，通过 CLI 或单独启动的 GUI 启动宿主时，除非已有匹配的插件信任记录，否则仍需在本机确认。以下 API 请求使用示例中的实例和声部 ID 查询贝斯控件。

```json
{"op":"query","entity":"parameters","filter":{"instance_id":"fx","part_id":"bass"}}
```

- 将返回的 `address` 传给 `get_parameter`，读取控制器当前值。若 `writable` 为真，可将该地址和当前修订号传给 `set_parameter`。从 25 改为 75 会在共享实例上存储 0.75，并增加一个全局撤销步骤。[脚本](automation.zh.md)发现和读取参数时同时需要 `project.read` 和 `plugins.read`，编辑和预览时同时需要 `project.write` 和 `plugins.write`。
- 创建曲线时，按 `native_address`（此处为 `plugin:fx:vst3_43`）找到标准参数行，检查 `automatable`。用该地址作为 `edit_curves` 的目标，取值范围为归一化的 0 到 1。编辑控制器后，标准参数行仍保留启动时的值。声部声明不会配置插件内部路由，也不会创建参数。
- 启动时若声部不匹配，绑定会被拒绝。之后若声部失配或注册被禁用，整个映射都会隐藏，旧地址的写入会被拒绝。仍在运行的宿主可以继续列出标准参数行，此时 `fallback` 为 `adapter_unavailable`。宿主重启后请重新查询。

## 编写处理器

从[清单](../examples/adapters/controls/adapter.json)开始。修改处理器字节后，更新其摘要，递增适配器版本并[批准更新](adapters.zh.md)。独立的[工作进程](../tools/adapter_worker.py)用受限的 Python 语法解释两个只有一条返回语句的函数。它只接收已注册的源码、参数 ID 及对应的提供方名称，绝不会导入处理器模块。可使用参数名、短字符串、最大为 65535 的非负整数字面量、`None`、相等比较、条件表达式以及有范围限制的整数 `+`、`-`、`*`、`//` 和 `%` 运算。调用、导入、属性访问和循环都无法通过验证。

1. `route(key, operation)` 返回 `read` 或 `write` 所用的已声明 ID。读取时保留原 ID。对不可用操作返回 `None`，内部端点的两种操作均应如此。写入端点必须支持读取、写入和撤销。标准化的 VST3 参数与 Macro 可共用槽位和单位。其他提供方之间不能相互替代。
2. `map_cc(key, value)` 将 0 至 127 的每个整数映射到此范围内互不重复的 CC 值。引擎用逆向表回读。只能写入的硬件 CC 无法加入这套离线历史。
3. 版本 1 最多接受 64 个来源和 16 KiB 的处理器文本。VST3、Macro 与模拟窗口滑块使用 0 到 1 的标量。CC、模拟厂商和预设控件使用 0 到 127 的整数。只有本机操作者能指定预设文件。来源名称不会被解析为路径。

`offline_controls` 状态版本为 1。组件流的首行是 JSON 头，包含 `format`（`velto.offline/1`）、`class_id`、`plugin_version` 和 `slots`。每个槽位用 `provider`、`source`、`readable` 和 `writable` 列出端点。后续每个槽位对应一行以 LF 结尾的 JSON 数字。整个组件流不得超过 64 KiB。引擎保留未修改的行及独立的控制器流。更改头信息后需要重新绑定。

## 停止或撤销授权

用 Ctrl+C 中断本地运行，或向 `adapter_runtime.prepare` 传入取消事件。工作进程默认超时为 3000 毫秒，`--timeout-ms` 可设为 1 至 30000。不支持的表达式、超时、取消或注册信息变化都会导致运行失败，已有映射文件和工程保持原样。

使用 `python -I -S $tool --root $store disable demo.controls` 禁用注册。滑块示例请将 `demo.controls` 替换为 `demo.editor`。引擎每次访问时都会复核注册表摘要。索引忙碌、缺失或变化时，编辑器授权随即终止，只保留只读的标准参数映射，并通过 `fallback` 说明原因。恢复索引无法重新打开该代次的编辑器。映射与其摘要或注册记录不符会导致启动失败。新会话不会继承绑定。接受有效的外部重载后，绑定会被清除。试用结束后请停止示例引擎。
