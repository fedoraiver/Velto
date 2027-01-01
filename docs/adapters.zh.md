# 注册和匹配插件适配器

[English](adapters.md) | 中文

使用 Python 3.10 或更高版本运行 [adapters.py](../tools/adapters.py)，即可检查他人分享的清单，查找适用于某个插件实例的参数声明。[Macro 和 MIDI CC](../examples/adapters/mock-macros.json) 以及[曲线和模块排列](../examples/adapters/offline/adapter.json) 两个示例使用虚构的 VST3 插件类型，无法据此判断真实插件的兼容性。

检查、注册和匹配都不会执行处理器代码。要[运行已批准的映射](adapter-runtime.zh.md)，请单独使用 `run` 命令，并在引擎启动时显式绑定结果。下方模拟实例无需处理器即可使用。

## 检查并注册

在仓库根目录依次运行以下 PowerShell 代码块。相对路径以调用者的工作目录为起点。请为注册表选择私有的专用目录，放在工程、收到的包和[动作包存储目录](packages.zh.md)之外。分享时只需提供清单和其中引用的源文件，存储目录留在本机。

```powershell
$tool = '.\tools\adapters.py'
$demo = (New-Item -ItemType Directory -Path (Join-Path $env:TEMP "Velto-$([guid]::NewGuid())")).FullName
$store = Join-Path $demo 'adapters'
$macros = '.\examples\adapters\mock-macros.json'
$state = '.\examples\adapters\offline\adapter.json'
$a = python -I -S $tool inspect $macros | ConvertFrom-Json
$b = python -I -S $tool inspect $state | ConvertFrom-Json
$a, $b | ConvertTo-Json -Depth 10
```

检查目标插件、参数来源、权限以及可能附带的处理器源码。每条结果的顶层 `sha256` 覆盖清单的原始字节，其中也包含处理器摘要。即使只改了换行符，原先的确认也可能失效。确认接受后，传入该摘要，并为每项请求的权限各写一个 `--allow`。缺少、重复或多给权限都会失败。

```powershell
python -I -S $tool --root $store register $macros --approve $a.sha256 --allow plugins.load
python -I -S $tool --root $store register $state --approve $b.sha256 --allow plugins.load
python -I -S $tool --root $store list
python -I -S $tool --root $store check
```

注册时会启用适配器。`list` 会列出所有记录，包括已禁用的适配器。`check` 会验证存储目录以及所有已注册的清单和处理器。命令成功时输出 JSON。参数无效或管理操作出错时，命令会向标准错误输出诊断，并以非零状态码退出。

## 匹配实例

插件格式、稳定的 Class ID 和确切的插件版本共同确定插件类型。文件路径和显示名称不参与匹配。每次调用都将调用方提供的稳定 `instance_id` 原样返回。两个实例可以使用同一个适配器，各自保留独立的状态。

```powershell
$keys = @('--format', 'vst3', '--class-id', $a.manifest.target.class_id, '--version', '2.0.0', '--instance-id', 'keys.1')
$fx = @('--format', 'vst3', '--class-id', $b.manifest.target.class_id, '--version', '3.1.0', '--instance-id', 'fx.2')
python -I -S $tool --root $store match @keys --parameter-id brightness --operation realtime
python -I -S $tool --root $store match @keys --parameter-id expression --operation read
python -I -S $tool --root $store match @fx --parameter-id mix --operation realtime
python -I -S $tool --root $store match @fx --parameter-id lfo.points --operation write
python -I -S $tool --root $store match @fx --parameter-id modules.order --operation automate
python -I -S $tool --root $store match @fx --failed
```

示例中的 Macro 声明支持实时控制。CC 11 只写。在同一个 `fx.2` 实例中，`mix` 指向编号为 42 的标准 VST3 参数，曲线和模块排列则使用特定版本的状态字段。曲线编辑属于单次状态变更，模块排列不支持自动化。最后一条命令模拟适配器失败。省略 `--parameter-id` 和 `--operation` 可发现全部参数。也可以将仓库根目录放入 Python 导入路径，直接调用同一个函数。

```python
from tools.adapters import match

def resolve(store, instance_id):
    return match(store, format="vst3", class_id="0123456789ABCDEF0123456789ABCDEF",
                 version="2.0.1", instance_id=instance_id, parameter_id="brightness",
                 operation="read")
```

- `interface: adapter` 返回 `instance_id`、`adapter_id`、`adapter_version`、已确认清单的 `sha256`、`permissions` 以及匹配的 `parameters`。指定一个参数 ID 可检查 `read`、`write`、`automate`、`realtime` 或 `undo`。检查不会执行相应操作。
- `interface: standard` 返回 `instance_id` 和 `reason`。调用方应使用标准接口并保留原始状态。写入失败后，切勿在名称相似的参数上重试。缺少注册记录、适配器已禁用、版本未知、匹配冲突、输入无效、能力不可用或存储目录忙碌或损坏时，都会回退。调用方传入 `failed=True` 时会得到 `adapter_failed`。这些都是正常的 JSON 结果。
- 禁用或撤销相互冲突的适配器即可消除歧义。只有唯一一个已启用的适配器匹配时，工具才会继续选择参数。每次查询都会重新读取注册表。请在音频线程之外查询，后续接入实际执行时还要重新检查权限。

## 编辑模拟实例

完成注册后，可用[离线工程](../examples/adapters/offline/Offline.veltopack)和[已构建的可执行文件](guide.zh.md)试用参数读写。两个终端使用同一个空闲端口。将 `.veltopack` 文件复制到临时目录。包内已包含两个状态资源。启动时显式传入完整的 `match` 输出和私有存储目录。引擎仅接受随附的 `demo.state` 声明、插件版本 `3.1.0`、工程中的插件 ID `mock_state` 及状态版本 `1`。

```powershell
$project = Join-Path $demo 'Offline.veltopack'
Copy-Item -LiteralPath '.\examples\adapters\offline\Offline.veltopack' -Destination $project
$match = Join-Path $demo 'match.json'
python -I -S $tool --root $store match --format vst3 --class-id $b.manifest.target.class_id --version 3.1.0 --instance-id fx |
    Set-Content -LiteralPath $match -Encoding utf8
$port = 47832
.\target\debug\velto-engine.exe $project --port $port --settings (Join-Path $demo 'settings.json') --adapter-fixture $store $match
```

在另一个终端查询可用字段，替换一条曲线，再撤销这次修改。GUI 命令面板、CLI 和 MCP 共用 `query`、`get_parameter`、`set_parameter`、`edit_plugin_parameter`、`preview_transaction` 和 `transaction`。请保持示例引擎运行，以便继续下一节。

```powershell
$velto = '.\target\debug\velto-cli.exe'
$port = 47832
'{"entity":"parameters","filter":{"instance_id":"fx"}}' | & $velto --port $port query -
$read = '{"address":"plugin:fx:lfo.points"}' | & $velto --port $port get_parameter - | ConvertFrom-Json
$points = @(@{id='start'; x=0; y=0.5}, @{id='peak'; x=0.4; y=1}, @{id='end'; x=1; y=0})
$edit = @{revision=$read.result.revision; address='plugin:fx:lfo.points'; value=$points}
$reply = $edit | ConvertTo-Json -Depth 6 | & $velto --port $port set_parameter - | ConvertFrom-Json
@{revision=$reply.result.revision} | ConvertTo-Json | & $velto --port $port undo -
```

- **身份。** `instance_id` 选择工程实例。示例中的 `fx2` 与 `fx` 共用两份初始状态流，但仍未绑定。若要绑定两个实例，给 `fx2` 单独生成匹配结果并重复传入该启动选项。模拟插件类没有二进制文件，因此 `module_id` 和 `fingerprint` 为空。[发现的模块](plugin-discovery.zh.md)可以提供多个 Class ID。Class ID 和模块 ID 都不能授权访问实例。只有标准参数的 `param_id` 是数值型 VST3 ParamID。局部标识 `key`、`provider` 和 `source` 共同说明字段的访问方式。参数描述、插件、状态和适配器各自有独立版本。
- **取值。** `mix` 是 ParamID 42 的归一化值，范围为 0 到 1。`voices` 是模拟厂商接口中的整数，范围为 1 到 16。`mode` 是宏，可选 `free` 或 `sync`。`enabled` 是布尔值。`label` 最多接受 1,024 个 UTF-8 字节。`model` 只读。`lfo.points` 接受 2 到 256 个对象，ID 必须唯一，由 1 到 96 个 ASCII 字母、数字、点、下划线或连字符组成。x 从 0 严格递增到 1，y 在 [0, 1] 范围内。`modules.order` 是包含 1 到 256 个唯一 ID 的数组，命名规则相同。替换时必须保留所有现有模块，每个模块恰好出现一次。
- **能力。** 引擎逐字段优先选择可用的标准参数，其次是厂商 API、MIDI CC 或宏，最后是版本化状态。离线写入仅适用于可读且可撤销的字段。模拟实例不支持实时控制、自动化、MIDI 发送、文件提供方或窗口控制。不能仅凭清单判断字段可编辑，写入失败后也不应换来源重试。
- **信任。** 匹配成功时返回 `format`、`class_id`、`plugin_version` 和已验证索引的摘要 `registry_sha256`。操作者在本机指定匹配文件和存储目录。连接到该会话的原生 API 客户端共享访问权限。[脚本](automation.zh.md)还需要额外权限。引擎每次调用都会复查存储目录。当注册表改变、忙碌或损坏时，只保留标准参数 `mix` 的只读访问，用 `fallback` 说明原因，直到原索引重新可用。若要改用新索引，请重新匹配并重启。启动时的匹配无效会在引擎开始处理请求前报错。新会话不会继承绑定。重新加载有效工程会清除绑定。
- **历史与错误。** 每次实际改变状态的单次写入或同实例批量操作都走[快照验证与统一撤销](plugin-history.zh.md)。预览不写资源，数值未变时保留重做历史。值无效或字段不支持返回 `invalid`，缺少授权或绑定返回 `denied`，修订号过期返回 `conflict`，状态资源不可用返回 `io`。请求格式有误时可能在解码阶段返回 `bad_request`。

[适配器接口](../engine/src/session/plugin_history/parameters.rs)只接受已显式绑定到历史系统的适配器提供的字段访问能力。此处的模拟状态格式仅供本示例使用。[离线映射运行环境](adapter-runtime.zh.md)使用另一种模拟设备。两种格式都不授权运行原生模块、厂商程序或 GUI 自动化。

## 编辑曲线点和调整模块顺序

在**检查器 → 插件设备 → 参数**或已绑定的自建面板中，点击可写列表的项目数。使用**上移**和**下移**调整现有 ID 的顺序。**取消**会丢弃草稿。**应用**会按当前修订号提交完整顺序，撤销一次即可恢复。排序不会创建或删除模块。

请使用随附的 `demo.state` 版本 `1.2.0`。已注册旧版时，需审核新版并显式更新。在第二个终端完成上面的撤销后，用同一批操作插入一个点并将模块 `a` 移到首位。

```powershell
$curve = '{"address":"plugin:fx:lfo.points"}' | & $velto --port $port get_parameter - | ConvertFrom-Json
$order = '{"address":"plugin:fx:modules.order"}' | & $velto --port $port get_parameter - | ConvertFrom-Json
$c = $curve.result.parameter
$o = $order.result.parameter
$batch = @{revision=$curve.result.revision; edits=@(
    @{op='edit_plugin_parameter'; address=$c.address; version=$c.edit.version; binding_id=$c.edit.binding_id
      change=@{action='insert_point'; point=@{id='peak'; x=0.4; y=1}}}
    @{op='edit_plugin_parameter'; address=$o.address; version=$o.edit.version; binding_id=$o.edit.binding_id
      change=@{action='move_item'; id='a'; position=0}}
)}
$body = $batch | ConvertTo-Json -Depth 8
$body | & $velto --port $port preview_transaction -
$commit = $body | & $velto --port $port transaction - | ConvertFrom-Json
@{revision=$commit.result.revision} | ConvertTo-Json | & $velto --port $port undo -
```

- **操作。** 读取各参数的 `edit.actions`。版本 1 的 `insert_point` 和 `move_point` 接受完整的 `point` 对象，`remove_point` 接受已有的 `id`，`move_item` 接受已有的 `id` 和从零开始的目标位置 `position`。插入时按 x 排序。移动时不能越过相邻点。每一步的结果都必须有效。同一批次中可以用 `set_parameter` 替换完整曲线、模块顺序或修改标准参数值。
- **绑定。** 复制对应地址的 `edit.version` 和 `edit.binding_id`。标识涵盖实例、插件类、插件版本、状态版本、模块指纹（如有）、适配器身份和当前字段能力。`edit` 缺失或为空时不提供结构化操作。过期标识会返回 `denied`。绑定变化后请重新读取描述。标识匹配本身不授予权限。脚本查询字段需同时具备 `project.read` 和 `plugins.read`，提交或预览编辑需同时具备 `project.write` 和 `plugins.write`。Python 的 `tx.edit_plugin_parameter` 和 JavaScript 的 `client.editPluginParameter` 使用相同字段。
- **手势。** 使用同一初始修订号预览每个方案。每次预览都从已保存的值开始。取消时直接丢弃方案，松手时只提交一次最终改动。发生编辑冲突后需重新读取。若一批操作结束时所有值都回到起点，则保留原始字节和重做历史。
- **验证。** 模拟适配器只替换 `Velto.MockState/1` 中选定的记录。未知记录和控制器状态流逐字节保持不变。预览和提交都在独立实例中恢复状态，比较两份状态流，并复核目标值和绑定。失败时当前实例、工程和历史均保持原样。要测试停用，可在另一个设置了相同变量的终端运行 `python -I -S $tool --root $store disable demo.state`。运行中的绑定会降级为只读的 ParamID 42。撤销可恢复已保存的字节，不会授予写权限。

## 禁用、更新、启用和撤销注册

禁用的适配器会保留其 ID。更新时必须使用相同 ID 和更高的适配器版本，并重新确认。更新会保留原来的启用状态。在临时目录中准备并检查一个新版本。

```powershell
python -I -S $tool --root $store disable demo.macros
python -I -S $tool --root $store match @keys
$next = Join-Path $demo 'next.json'
$copy = Get-Content -Raw -LiteralPath $macros | ConvertFrom-Json
$copy.version = '1.1.0'
$copy | ConvertTo-Json -Depth 10 | Set-Content -Encoding UTF8 -LiteralPath $next
$c = python -I -S $tool inspect $next | ConvertFrom-Json
$c | ConvertTo-Json -Depth 10
```

检查后确认更新。启用时，另行确认已安装的副本。`revoke` 会移除注册记录和存储的处理器。最后一条命令返回 `[]`。

```powershell
python -I -S $tool --root $store update demo.macros $next --approve $c.sha256 --allow plugins.load
python -I -S $tool --root $store enable demo.macros --approve $c.sha256 --allow plugins.load
python -I -S $tool --root $store revoke demo.macros
python -I -S $tool --root $store revoke demo.state
python -I -S $tool --root $store list
```

## 编写清单

可以从任一示例开始修改。按照[包 ID 规则](packages.zh.md)指定唯一的 `id`，并填写适配器 `version`。将 `target.format` 设为 `vst3`，`target.class_id` 设为不全为零的 32 位十六进制字符串，在 `target.versions` 中列出 1 至 128 个不同的受支持插件版本。匹配 Class ID 时忽略大小写。两种版本号均使用数字形式的 `major.minor.patch`，每段最多九位，不允许前导零。只有列出的版本才能匹配。

`permissions` 必须恰好包含所有声明所需的权限。各项权限单独授予。加载工程、布局、面板或设置均不能批准清单。

| 声明 | 来源 | 所需权限 |
| --- | --- | --- |
| `vst3`、`midi_cc` | 无符号 32 位参数编号，或 0 至 127 的 CC 编号 | `plugins.load` |
| `macro`、`vendor_api`、`plugin_state` | Macro 名称、厂商控件名或状态字段名 | `plugins.load` |
| `preset_file` | 预设字段名 | `files.read`，可写时还需 `files.write` |
| `window` | 窗口控件标识符 | `plugins.load` 和 `windows.control` |
| 可选的顶层 `path` 和 `sha256` | 符合[包文件规则](packages.zh.md)的 UTF-8 Python 文件相对路径和小写摘要 | `code.run` |

可在顶层添加 `key_map`，使用[琴键映射](guide.zh.md)的 JSON 格式，例如 `{"keys":[{"midi":24,"name":"Short","keyswitch":true}]}`。已批准并启用的适配器匹配成功后，`match` 在发现结果中返回该字段和调用者提供的 `instance_id`。要应用映射，请将两者分别传给 `set_key_map` 的 `map` 和 `instance`，并指定轨道和修订号。匹配本身不会编辑工程或加载插件。只提供非空映射时，使用 `"parameters":[]` 和 `"permissions":[]`，省略处理程序。

声明控件时，在 `parameters` 中列出 1 至 1,024 项。每项的 `id` 在适配器内唯一，由 1 至 96 个 ASCII 字母、数字、点、下划线或连字符组成。按上表选择 `provider`，将 `source` 设为对应的编号或最多 256 个字符的非空白名称。`source` 只记录元数据，工具不会据此打开本地文件。

- 标量控件的 `type` 可用 `scalar`、`integer`、`boolean` 或 `enum`。除 VST3 参数、CC 和 Macro 外，其他来源也可以声明 `string`、`curve` 或 `array`。枚举必须提供互不重复且非空白的 `choices`。数值控件可选填成对的 `min` 和 `max`。`unit` 用于显示单位。
- 必须明确填写 `readable`、`writable`、`automatable`、`realtime` 和 `undoable` 五个布尔值。参数至少可读或可写。支持撤销的参数必须可读且可写。可写的状态和预设字段必须声明支持撤销。
- 自动化要求控件是可写的标量。状态、预设和窗口操作不支持自动化。实时控制还要求来源是 VST3 参数、CC 或 Macro。这些声明不会授权音频回调运行脚本。

## 状态和信任边界

调用方保留原始的不透明状态，包括未知字段。`undoable` 只描述能力。宿主必须校验和恢复快照，沿用引擎公共 `undo`/`redo` 的单一工程历史，每次产生变更的手势或事务只记一步。注册、匹配、扫描、回读、恢复、数值未变的操作、实时演奏和调制均不产生工程历史。撤销和恢复不会授权执行代码或授予权限。

本地管理工具会锁定存储目录，暂存并复核内容，然后原子替换 `adapters.json`。处理器以纯文本数据保存并校验摘要。每份清单上限为 512 KiB，每个处理器上限为 256 KiB，最多注册 128 个适配器，编码后的索引上限为 4 MiB。摘要无法证明作者身份，也无法防止整个存储目录被替换。若怀疑内容被篡改或更新中断，请用检查过的源文件在新目录中重建注册表。

无需构建 Velto 即可运行离线检查。

```powershell
python -m unittest discover -s tools -p test_adapters.py -v
```

## 映射运行中的 VST3 实例

可自行修改[范围映射示例](../examples/adapters/host-range.json)清单。ParamID 42 的归一化值线性映射到 −24 至 +24 dB 的 `trim`，ParamID 43 映射到 0 至 100% 的 `mix`。控制器值 0.25 读作 −12 dB，写入 +6 dB 对应 0.625。仅当参数采用相应的线性刻度时，才使用这些单位和名称。

### 在没有插件时试用映射

在 Windows x64 上，从仓库根目录运行以下专项测试。测试使用 Python 3.10 或更高版本在临时目录中注册并匹配示例，通过无声测试工作进程验证私有管道、状态检查、撤权和共享历史。测试进程不包含原生加载器或处理线程。

```powershell
cargo test --locked -j 1 -p velto-engine 'session::plugin_history::parameters::tests::hosted::' -- --test-threads=1
```

以下 PowerShell 代码也可直接用所给的虚构身份执行到生成匹配文件为止。请使用全新存储目录。虚构的匹配结果无法绑定原生设备。

```powershell
$demo = (New-Item -ItemType Directory -Path (Join-Path $env:TEMP "Velto-$([guid]::NewGuid())")).FullName
$store = Join-Path $demo 'private'
$tool = '.\tools\adapters.py'
$manifest = Join-Path $demo 'adapter.json'
Copy-Item -LiteralPath '.\examples\adapters\host-range.json' -Destination $manifest
$module = 'fixture'
$binary = 'a' * 64
$instance = 'fx'
$version = '1.2.3'
```

### 编写并批准映射

实际使用时，先在工程副本中启动[宿主](plugin-host.zh.md)。将 `list_plugin_hosts` 中同一实例的 `module_id`、`fingerprint`、`instance` 和 `plugin_version` 分别填入上面的四个变量。检查前先编辑复制出的清单，设置唯一的适配器 ID 和版本、确切的 Class ID、支持的工厂版本以及所需的 ParamID、范围和单位。修改已安装的清单时，须递增适配器版本并批准更新。

使用 `--adapter-host` 时，声明 1 至 64 个各不相同、可读且带数值上下限的 `vst3` 标量控件。宿主要求对应的标准参数连续、可见并支持自动化。要允许写入，将 `writable` 和 `undoable` 都设为 true，只读时都设为 false。只接受 `plugins.load` 权限。此接口不运行 Python 处理器，也不访问私有状态字段、窗口、MIDI、文件或厂商端点。

```powershell
$review = python -I -S $tool inspect $manifest | ConvertFrom-Json
$review | ConvertTo-Json -Depth 12
```

授权前请核对完整声明。提供两个模块标识值，并使用自己在本机生成的完整匹配文件的摘要。

```powershell
python -I -S $tool --root $store register $manifest --approve $review.sha256 --allow plugins.load
if ($LASTEXITCODE -ne 0) { throw 'Registration failed' }
$file = Join-Path $demo 'host.json'
$target = @('--format', 'vst3', '--class-id', $review.manifest.target.class_id, '--version', $version, '--instance-id', $instance)
python -I -S $tool --root $store match @target --module-id $module --fingerprint $binary | Set-Content -LiteralPath $file -Encoding utf8
if ($LASTEXITCODE -ne 0) { throw 'Match failed' }
Get-Content -LiteralPath $file
$pin = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash.ToLowerInvariant()
```

### 读取并提交修改

[重新构建 Windows x64 桥接库](plugin-host.zh.md)后，将 `$project` 设为 `.veltopack` 工程包副本的路径。副本中应已启用该设备并固定其指纹。选用空闲的回环端口。启动引擎和桌面端时，传入私有存储目录、匹配文件及其摘要。

```powershell
$port = 47835
.\target\debug\velto-engine.exe $project --desktop --settings (Join-Path $demo 'settings.json') --port $port --adapter-host $store $file $pin
```

在引擎启动的桌面端[查找模块](plugin-discovery.zh.md)，必要时扫描插件工厂，然后启动宿主。直接执行这些操作时，Velto 不会弹出确认框。CLI 和单独启动的 GUI 搜索默认目录仍需本机授权，每次扫描工厂也需在本机确认。启动宿主时，除非已有匹配的插件信任记录，否则仍需确认。映射本身不授予这些权限。

在另一终端中换成自己的实例 ID、参数键和范围内的值。示例使用 `fx` 和 `trim`。检查器、CLI、MCP 和已授权的操作共用返回的地址。脚本发现或读取参数需要 `project.read` 和 `plugins.read`，编辑和预览需要 `project.write` 和 `plugins.write`。

```powershell
$velto = '.\target\debug\velto-cli.exe'
$port = 47835
$filter = @{entity='parameters'; filter=@{instance_id='fx'; value_source='host_controller'}}
$page = $filter | ConvertTo-Json | & $velto --port $port query - | ConvertFrom-Json
$row = $page.result.items | Where-Object address -like '*.trim'
if (!$row.writable) { throw 'Check the approved mapping and state support' }
$read = @{address=$row.address} | ConvertTo-Json | & $velto --port $port get_parameter - | ConvertFrom-Json
@{address=$row.address; value=6; revision=$read.result.revision} | ConvertTo-Json | & $velto --port $port set_parameter -
```

- **身份。** 原样使用返回的地址，例如 `plugin:fx:host.7.trim`。重启后代次会变化。引擎会核对注册记录、模块、指纹、类、工厂版本、实例、状态版本和运行代次。版本缺失、旧桥接库缺少可选导出、注册记录不可用或映射不兼容时，只保留带有 `fallback: adapter_unavailable` 的标准参数行。过期写入不会改用其他地址。禁用或撤销注册即可收回权限。加载有效的外部修改时会清除绑定。新会话需要另行指定启动参数。
- **数值。** `value_source: host_controller` 表示读取当前控制器，`normalized_value` 表示底层归一化值。映射地址不接受按拍读取、自动化或录制。标准地址 `vst3_42` 保留原有的启动值和曲线语义。无法验证状态历史时，映射控件只读。
- **历史。** 用 `preview_transaction` 和 `transaction` 在同一修订号下对单个实例最多提交 128 次标量编辑。工作进程先将运行实例的状态与原始快照核对，再用获批工厂创建独立实例。它在零采样帧的处理调用中应用参数，再验证两条状态流和所有请求值。预览不改变运行实例或工程。提交时，工作进程将候选状态恢复到运行设备，并在引擎替换工程文件前核对控制器读回值。一批生效的修改只增加一步撤销。恢复或最终读回失败时，引擎会停用该组工作进程，保留原工程和历史。若插件拒绝零采样帧调用、对参数取整或无法稳定还原状态，写入可能被拒绝。真实插件兼容性尚未验证。

### 读取一个已授权的 Windows 编辑器控件

若 VST3 控件提供稳定的 Windows UI 自动化 ID 和数值范围，可参考[无障碍示例](../examples/adapters/host-access.json)。将 `source` 设为完整 ID，将 `min` 和 `max` 设为控件原生范围的上下限。示例使用虚构的插件，以 dB 读取 `OutputTrim`，同时保留独立的标准 Mix 映射。

1. 在单独的存储目录中按上述步骤检查和匹配这份清单。注册时同时授予 `--allow plugins.load` 和 `--allow windows.control`。检查完整匹配结果，包括锁定的模块和二进制指纹。
2. 启动时使用 `--desktop` 和 `--adapter-access store match.json sha256`。后者允许本次引擎会话的本机客户端读取指定字段。打开编辑器、加载工程或布局、单独使用 `--adapter-host` 都不会授予此读取权限。
3. 在引擎启动的桌面端直接启动宿主并[打开原生编辑器](plugin-history.zh.md)，两步都无需在 Velto 中确认。通过 CLI 或单独启动的 GUI 操作时，每一步都需要本机批准或匹配的信任记录。刷新**参数**或查询实例。把返回的 `editor_range` 行的地址传给 `get_parameter`。脚本需要 `project.read`、`plugins.read` 和 `windows.control`。窗口关闭后该行不可用，重新启动宿主后旧地址失效。

每份声明允许一个 `window` 标量和最多 63 个标准控件。工作进程只检查自己可见的窗口，要求与进程、ID 和 RangeValue 范围匹配的后代控件唯一、已启用、可见且不属于密码输入框。控件缺失、匹配不唯一或桥接库过旧时会省略该字段，直接读取会失败。读取不改变状态或历史，不支持写入、自动化、发送输入或读取其他应用。[Windows UI 自动化读取器](../engine/src/plugins/host/native/accessibility.cpp)在[独立的 COM 线程](https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-threading)上运行。目前只验证了模拟控件。
