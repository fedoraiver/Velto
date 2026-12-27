# 注册和匹配插件适配器

[English](adapters.md) | 中文

使用 Python 3.10 或更高版本运行 [adapters.py](../tools/adapters.py)，即可检查他人分享的清单，查找适用于某个插件实例的参数声明。[Macro 和 MIDI CC](../examples/adapters/mock-macros.json) 以及[曲线和模块排列](../examples/adapters/mock-state.json) 两个示例使用虚构的 VST3 插件类型，无法据此判断真实插件的兼容性。

**仅用于发现。** 工具不会加载插件、导入处理器、发送 MIDI、打开预设、控制窗口或编辑插件状态。它独立于引擎运行。目前引擎、图形界面和 MCP 尚未接入注册表。

## 检查并注册

在仓库根目录依次运行以下 PowerShell 代码块。相对路径以调用者的工作目录为起点。请为注册表选择私有的专用目录，放在工程、收到的包和[动作包存储目录](packages.zh.md)之外。分享时只需提供清单和其中引用的源文件，存储目录留在本机。

```powershell
$tool = '.\tools\adapters.py'
$demo = (New-Item -ItemType Directory -Path (Join-Path $env:TEMP "Velto-$([guid]::NewGuid())")).FullName
$store = Join-Path $demo 'adapters'
$macros = '.\examples\adapters\mock-macros.json'
$state = '.\examples\adapters\mock-state.json'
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

可以从任一示例开始修改。按照[包 ID 规则](packages.zh.md)指定唯一的 `id`，并填写适配器 `version`。将 `target.format` 设为 `vst3`，`target.class_id` 设为不全为零的 32 位十六进制字符串，在 `target.versions` 中列出 1 至 128 个不同的受支持插件版本。匹配 Class ID 时忽略大小写。两种版本号均使用数字形式的 `major.minor.patch`，每段最多九位，不允许前导零。未列出的版本一律视为不兼容。

`permissions` 必须恰好包含所有声明所需的权限。各项权限单独授予。加载工程、布局、面板或设置均不能批准清单。

| 声明 | 来源 | 所需权限 |
| --- | --- | --- |
| `vst3`、`midi_cc` | 无符号 32 位参数编号，或 0 至 127 的 CC 编号 | `plugins.load` |
| `macro`、`vendor_api`、`plugin_state` | Macro 名称、厂商控件名或状态字段名 | `plugins.load` |
| `preset_file` | 预设字段名 | `files.read`，可写时还需 `files.write` |
| `window` | 窗口控件标识符 | `plugins.load` 和 `windows.control` |
| 可选的顶层 `path` 和 `sha256` | 符合[包文件规则](packages.zh.md)的 UTF-8 Python 文件相对路径和小写摘要 | `code.run` |

`parameters` 包含 1 至 1024 个参数。每个参数的 `id` 在适配器内唯一，由 1 至 96 个 ASCII 字母、数字、点、下划线或连字符组成。按表中声明设置 `provider`，将 `source` 设为对应的编号或最多 256 个字符的非空白名称。来源只用于描述元数据，工具不会据此打开本地文件。

- 标量控件的 `type` 可用 `scalar`、`integer`、`boolean` 或 `enum`。除 VST3 参数、CC 和 Macro 外，其他来源也可以声明 `string`、`curve` 或 `array`。枚举必须提供互不重复且非空白的 `choices`。数值控件可选填成对的 `min` 和 `max`。`unit` 用于显示单位。
- 必须明确填写 `readable`、`writable`、`automatable`、`realtime` 和 `undoable` 五个布尔值。参数至少可读或可写。支持撤销的参数必须可读且可写。可写的状态和预设字段必须声明支持撤销。
- 自动化要求控件是可写的标量。状态、预设和窗口操作不支持自动化。实时控制还要求来源是 VST3 参数、CC 或 Macro。这些声明不会授权音频回调运行脚本。

## 状态和信任边界

调用方保留原始的不透明状态，包括未知字段。`undoable` 只描述能力。后续宿主应校验和恢复快照，沿用引擎公共 `undo`/`redo` 的单一工程历史，每次产生变更的手势或事务只记一步。注册、匹配、扫描、回读、恢复、数值未变的操作、实时演奏和调制均不产生工程历史。撤销和恢复不会授权执行代码或授予权限。

本地管理工具会锁定存储目录，暂存并复核内容，然后原子替换 `adapters.json`。处理器以纯文本数据保存并校验摘要。每份清单上限为 512 KiB，每个处理器上限为 256 KiB，最多注册 128 个适配器，编码后的索引上限为 4 MiB。摘要无法证明作者身份，也无法防止整个存储目录被替换。若怀疑内容被篡改或更新中断，请用检查过的源文件在新目录中重建注册表。

无需构建 Velto 即可运行离线检查。

```powershell
python -m unittest discover -s tools -p test_adapters.py -v
```
