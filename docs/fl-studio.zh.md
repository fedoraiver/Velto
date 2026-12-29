# 将 FL Studio VSTi Multi 映射到 Velto 轨道

[English](fl-studio.md) | 中文

## 打开无声布局

[FL Studio 工程包](../examples/FL-Studio/FL-Studio.veltopack)包含三条空白编排轨道和一个已旁通、未授权的 VST3 占位设备。它的虚构类 ID 只标识此占位设备。[可复用的分轨映射](../examples/FL-Studio/parts.json)与工程包位于同一目录。打开工程无需第三方插件，也不会启动插件宿主。

安装 Velto 的[前置依赖](../README.zh.md)后，用独立设置打开工程副本。请从仓库根目录运行以下命令。显式指定 `-Port` 可直连引擎，端口有冲突时可改用其他空闲端口。脚本从 `target/use` 启动 Velto。要复用已校验的程序，在最后一条命令末尾加上 `-UseExisting`。

```powershell
$demo = Join-Path $env:TEMP "Velto-FL-$([guid]::NewGuid())"
New-Item -ItemType Directory -Path $demo | Out-Null
Copy-Item -LiteralPath .\examples\FL-Studio\FL-Studio.veltopack -Destination $demo
.\tools\Start-Velto.ps1 -Project "$demo\FL-Studio.veltopack" -Port 47352 -Settings "$demo\settings.json"
```

保持启动终端打开。在第二个终端切换到仓库根目录，用相同端口执行 CLI 命令。对该副本调用 `list_plugin_devices`。应看到一个设备 `fl_placeholder`，位于 `keys` 的 `position: 0`，且 `bypassed: true`、`load_authorized: false`，以及 `parts` 下的三条记录。宿主加载兼容乐器后，设备所在轨道接收主立体声输出。另外两条轨道各有独立返回，`part_bass` 来自 `wrapper:1`，`part_lead` 来自 `wrapper:2`。示例没有片段或音符，因此保持无声。

## 在 Windows x64 上直接查找 FL Studio VSTi Multi

使用本地构建的 [VST2 宿主](plugin-host.zh.md)。直接托管无需包装器或 VST3 桥接库。以下步骤用于手动检查兼容性，尚未实测安装的 Multi DLL、编辑器及其在 Velto 中的行为。

1. 在 Image-Line 安装程序中启用 **FL plugin (64bit) → VSTi**。若已安装 FL Studio，可在 Windows 开始菜单的 Image-Line 文件夹中运行 **Install plugin version**。记下 VST2 目录（默认为 `C:\Program Files\Common Files\VST2`），使用自己的 Image-Line 账户解锁 FL Studio。加载已安装的 VSTi 时选择 Multi 版本。见 [Image-Line VST 手册](https://www.image-line.com/fl-studio-learning-content/fl-studio-online-manual/html/flstudio_vst_plugin.htm)和 [Image-Line 解锁说明](https://www.image-line.com/fl-studio-learning-content/fl-studio-online-manual/html/menu_help.htm)。
2. 在引擎启动的桌面端打开**设置 → 插件**，确认安装目录已对 VST2 启用。若列表中没有该目录，请先添加，再选择**查找插件**。也可以在上面的启动命令末尾加上 `-Vst2Dir "D:\My VST2"`，并换成实际目录。显式指定启动目录会替换整个默认列表。见[搜索目录与权限](plugin-discovery.zh.md)。
3. 按路径找到 x64 Multi `.dll`。核实来源和指纹后再选择**扫描**。此操作会以你的 Windows 账户权限创建插件实例，已验证的桌面端不会再次弹出 Velto 确认框。等待 `list_plugins` 返回 `busy: false`，核对 `format: "vst2"`、Multi 乐器类及其 8 位 `cid`。复制该 `cid` 和同一模块的 `fingerprint`。若找不到文件、扫描失败或只有单输出版本，请停下来检查安装情况和诊断信息。

构建仅供本地使用，请勿分发 VST2 宿主二进制文件。根据 [Steinberg 授权 FAQ](https://steinbergmedia.github.io/vst3_dev_portal/pages/FAQ/Licensing.html)，分发二进制文件须持有 2018 年 10 月前签署的 VST2 协议。VST3 SDK 许可证不授予 VST2 权利。FL Studio 和可选包装器的许可证需自行准备。

## 替换占位设备并重建声部映射

设备所在轨道必须是源轨道，不能接收其他轨道的发送或输出。此映射要求乐器能接收 MIDI，**没有音频输入**，并提供至少三对立体声输出。示例中的 `wrapper` 只是插入位 ID，可以直接放置 VST2 设备。

**在检查器中编辑声部。** 打开设备所在轨道的**检查器 → 插件设备 → 乐器声部**。替换占位设备前，先选**清空声部**，再确认**移除所有声部**。替换后，可用 **FLEX · Sytrus · Harmor 模板**在三条可用的 MIDI 轨道上填写草稿。实际乐器仍需在 FL Studio 中选择。编辑各声部的名称和 MIDI 通道。设备所在轨道固定使用 OUT 1，只有次级声部可以更改轨道和 OUT。选择**应用声部**可一次提交映射和发送。 检查器从目录替换设备时，默认会启动宿主并尝试打开编辑器。如需先配置声部，请在替换前关闭自动启动。`fl_synth` 是 CLI 示例 ID，使用桌面时请核对实际实例 ID。

各声部所在轨道显示共享实例及各自的返回，所有声部共用一个原生编辑器。更改已连接的总线后，受影响的宿主组会被移除。请对设备执行 `start` 来使用新布局。`restart` 仅适用于仍有故障记录的代次。经验证的桌面无需 Velto 确认。

**用 CLI 重建示例。** 每次写入都使用 `list_plugin_devices` 返回的当前 `revision`。如果尚未在检查器中清空声部，请在示例副本上调用 `set_instrument_parts`，将 `instance` 设为 `fl_placeholder`，将 `parts` 设为 `[]`。这会解除声部映射并移除其管理的返回发送，随后才可替换插槽内的设备。

调用 `edit_plugin_device`，传入新的 `revision`、`action: "replace"`、`instance: "fl_placeholder"`、`new_instance: "fl_synth"`、`format: "vst2"`，将 `class_id` 设为扫描得到的 Multi `cid`，并填入复制的 `fingerprint`。通过 CLI 编辑后，新设备保留在 `keys` 的首个插槽 `wrapper`，处于启用状态，但仍未获准加载。见[设备编辑说明](plugin-history.zh.md)。

使用 `parts.json` 作为 `set_instrument_parts` 的参数。添加当前 `revision`，并将顶层及三条记录的 `instance` 都改成新放置的设备实例 ID（上例为 `fl_synth`）。若要在另一工程中复用，把乐器放到设备所在轨道的首个插槽，另建两条 MIDI 轨道，再更新轨道 ID 和有冲突的分轨 ID。各分轨使用不同的轨道、MIDI 通道和立体声输出编号。将输出 1 分给设备所在轨道，三条分轨均不放置音频片段。

从仓库根目录执行以下命令，在替换设备后应用映射。将 `$port` 设为打开副本所用的端口。如写入失败，先检查报错并取得当前修订号，再重试。

```powershell
$velto = '.\target\use\velto.exe'
$port = 47352
$map = Get-Content -Raw -LiteralPath .\examples\FL-Studio\parts.json | ConvertFrom-Json
$map.instance = 'fl_synth'
$map.parts | ForEach-Object { $_.instance = $map.instance }
$devices = & $velto --port $port list_plugin_devices | ConvertFrom-Json
if (-not $devices.ok) { throw $devices.error }
$map | Add-Member -NotePropertyName revision -NotePropertyValue $devices.result.revision
$map | ConvertTo-Json -Depth 5 -Compress | & $velto --port $port set_instrument_parts -
```

用 `list_plugin_devices` 读回设备和分轨，并用 `get` 读取工程源文本。核对首插槽中只有一个设备，格式、类 ID 和指纹与所选设备相符，三条分轨均指向该实例，且设备所在插槽分别向 `bass` 和 `lead` 发出返回。`set_instrument_parts` 会替换该实例的整套映射，并在映射发生变化时将变更及其受管理的发送记为一个撤销步骤。工程立体声输出从 1 编号。插槽取样总线 0 是主通路，所以工程输出 2 和 3 使用取样索引 1 和 2。

## 手动映射 MIDI 和立体声返回

Velto 把各声部轨道的编排音符、实时输入音符和琴键试听按各自的 `midi_channel` 发送到同一台已获授权的乐器。各轨道接收自己的 `output`。乐器缺失、被旁通或不可用时，声部保持静音。请在 FL Studio 和可选的包装器内手动配置对应的通道和输出。`mixer_insert` 仅记录你在 FL Studio 内选择的混音器轨道。

FL 混音器插入轨的效果在信号返回 Velto 前生效。要在返回后处理信号，请在 Velto 的接收轨道上添加插入效果器。FL Studio VSTi Multi 无法把任意 Velto 轨道的音频作为效果器输入。另建连接的限制见[外部路由评估](fl-external-fx.zh.md)。

| Velto 轨道 | MIDI 通道 | FL 混音器插入轨 | FL 混音器 OUT | Velto 立体声对 | Velto 返回 |
| --- | --- | --- | --- | --- | --- |
| `keys` | 1 | 1 | FL 1 | 1（通道 1–2） | 设备所在轨道的主通路 |
| `bass` | 2 | 2 | FL 2 | 2（通道 3–4） | `part_bass` |
| `lead` | 3 | 3 | FL 3 | 3（通道 5–6） | `part_lead` |

1. 映射完成后，按需通过[宿主控件](plugin-host.zh.md)对乐器执行 `start`。在 `list_plugin_hosts` 中核对运行中的 `fl_synth`，确认 `instrument: true`、`audio_inputs: 0` 且 `audio_outputs` 至少为 3。若 `editor_supported` 为 true，打开原生编辑器并点击 FL Studio 图标进入 FL 界面。若所需的布局或界面不可用，请停止操作。启动宿主和打开编辑器时，已验证的桌面端均不弹 Velto 确认框。
2. 在 FL Studio 中选用三个乐器通道，并按表手动核对每个 MIDI 通道触发的是哪个乐器。用 Channel Rack 的混音器路由选择器将各个乐器分配到独立的混音器插入轨，再在每个插入轨的 **OUT** 选择器中选中对应的 FL 输出。MIDI 通道、混音器插入轨和 OUT 各自独立设置。见 [Image-Line VST 手册](https://www.image-line.com/fl-studio-learning-content/fl-studio-online-manual/html/flstudio_vst_plugin.htm)和 [Image-Line 混音器路由](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/mixer_iorouting.htm)。
3. 在 FL 混音器中，关闭每条直接返回的插入轨向 **Master** 的发送，并检查是否有经其他混音器轨道绕到 Master 的发送。保持 FL Master 混音与各返回输出分离，避免听到第二份信号，包括 FL 1 上的重复。核对每对立体声输出只到达分配给它的 Velto 轨道。见 [Image-Line 混音器路由](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/mixer_iorouting.htm)。
4. 另存一份 FL 工程。若 `can_save_state` 为 true，请在运行中的实例上显式[保存插件状态](plugin-history.zh.md)，并在 `list_plugin_devices` 中核对新引用。直接托管 VST2 时不会自动保存编辑器手势。依赖快照前请另行验证能否恢复。

## 可选的 VST3 包装器路径

如果已有使用包装器的配置，可按上文替换设备并设置映射，以下几处需要调整。

1. 另行安装并授权 Windows x64 乐器包装器。包装器需能加载 VST2，并以 VST3 形式向宿主提供 MIDI 输入和多个立体声输出。下文以 Blue Cat 的 PatchWork Synth 为候选。将它的 **VST3 乐器版**装到 [Velto 的发现目录](plugin-discovery.zh.md)，使用自己的 Blue Cat 许可证注册。在 PatchWork 的 VST 搜索设置中填写 VST2 目录。Velto 发现外层 VST3，由 PatchWork 加载内层 FL Studio VSTi Multi。见 [Blue Cat PatchWork 手册](https://www.bluecataudio.com/Doc/Product_PatchWork/)和 [Blue Cat 注册说明](https://www.bluecataudio.com/HelpDesk/knowledgebase.php?article=14)。
2. 替换时使用 `format: "vst3"` 及**外层乐器**的 `cid` 和 `fingerprint`。包装器需要事件输入、零条音频输入总线和 [VST3 桥接库](plugin-host.zh.md)。启动包装器并打开编辑器。在 PatchWork 的一个插槽中，通过 **Load VST** 加载 FL Studio VSTi Multi。将该插槽的 MIDI 输入选为 **Host**，允许通道 1–3 通过，保持通道编号。通过 **Audio I/O** 核对 FL 1、FL 2 和 FL 3 是否按上表顺序到达三对独立的外层立体声输出。见 [Blue Cat PatchWork 手册](https://www.bluecataudio.com/Doc/Product_PatchWork/)。
3. FL Studio VSTi Multi 内部最多提供 16 对立体声输出。外层 PatchWork Synth 最多提供 16 个**音频通道**，即至多 8 对立体声输出，含主输出。Velto VST3 工作进程当前最多接受 16 条立体声输出总线，含主总线。使用这三条轨道时，请确认包装器实际提供了 Velto 能协商的布局，且包含主输出和两对辅助输出。兼容性取决于已安装的版本和总线布局。见 [Image-Line VST 手册](https://www.image-line.com/fl-studio-learning-content/fl-studio-online-manual/html/flstudio_vst_plugin.htm)、[Blue Cat PatchWork 手册](https://www.bluecataudio.com/Doc/Product_PatchWork/)和 [Velto 宿主说明](plugin-host.zh.md)。

## 验证本地配置

1. 启动后，反复调用 `list_plugin_hosts` 直到 `busy` 为 false。检查运行中的实例及其 `audio_outputs`，确认主输出和两条辅助总线均可用。如启动或总线协商失败，检查报错并停止本次验证。离线映射仍可用于检查布局。
2. 逐一检查各声部。依次从 `keys`、`bass`、`lead` 各发送一个短音符。在 FL Studio 内确认每个音符只触发预期的乐器和混音器插入轨。更改 Channel Rack 的次序或路由后重新核对。
3. 如果乐器能在 Velto 中运行，请先在 Velto 中开始播放，检查期间保持播放，必要时可循环播放选区。播放、实时输入和效果尾音都结束后，混音器可能静音。在 FL Studio 内逐个触发乐器，从插入轨电平表沿所选输出检查到指定的 Velto 轨道电平表。测试输出 2 和 3 时，确认 `keys` 电平表无信号。将负责接收的 Velto 轨道静音，确认该信号从 Velto 主输出消失。如果仍有信号，重新检查 FL Master 发送和输出映射。

随附示例的检查仅覆盖工程文本和路由声明。直接托管和包装器路径均未使用真实插件验证。编辑器操作、MIDI 与音频路由、同步、参数访问、状态恢复及导出均未实测。
