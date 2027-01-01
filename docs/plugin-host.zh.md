# 在 Velto 中托管 VST2、VST3 和 CLAP

[English](plugin-host.md) | 中文

Velto 在 Windows x64 的 Rust 工作进程内通过小型 C ABI 调用 [Steinberg VST3 SDK 3.8.1](https://steinbergmedia.github.io/vst3_dev_portal/pages/Versions/Version%2B3.8.1.html)。可选的 VST3 桥接库使用 C ABI 9，须[按名称导出四个函数](../engine/src/plugins/host/bridge.rs)。[工作进程私有 IPC 协议第 22 版](../engine/src/plugins/host/ipc.rs)传递[逐音符表情](note-expression.zh.md)、VST2 声道声明、编辑器定位更新、客户区测量结果和乐器唤醒请求，在打开映射前核对共享内存大小，并支持[映射参数读取与暂存编辑](adapters.zh.md)。内置 [CLAP 宿主](../engine/src/plugins/host/clap/mod.rs)直接使用 [CLAP 1.x C ABI](https://github.com/free-audio/clap/blob/main/include/clap/plugin.h)。只有包含 VST3 的插件组需要桥接库。Windows x64 工作进程通过 Rust 直接托管 VST2。真实插件、音频与实际导出尚未验证。

## 启动和停止原生插件链

先[查找插件](plugin-discovery.zh.md)，再用确切指纹[放置设备](plugin-history.zh.md)，保持设备启用。在音频设置中选择所需采样率，或用该采样率启动引擎。在设备打开之前，工作进程使用选定的采样率，默认为 48000 Hz。若实际采样率不同，需停止并重新启动宿主。

默认情况下，从轨道头、混音器、浏览器或检查器添加或替换带有模块指纹的目录插件时，Velto 会单独启动该实例。手动创建离线占位设备或放置已有状态不会触发启动。若支持原生界面，Velto 会等编辑器打开或获得焦点后再显示[插件容器](plugin-wrapper.zh.md)。运行中的实例若不支持原生编辑器，则打开**参数**页。**设置 → 插件**中的这两项默认开启。关闭自动开窗可让宿主在后台运行，关闭自动启动则两步都改为手动操作。偏好独立于工程历史。撤销添加会移除该设备，并取消待处理的开窗请求。打开工程、恢复布局或收到其他客户端的设备编辑都不会自行启动新实例。

Velto 最多等待 120 秒让工作进程加载插件，打开原生编辑器另有独立的 120 秒时限。开窗异步进行。等待期间再次请求开窗不会创建第二个实例。可通过宿主和编辑器状态区分等待中和失败。

使用出厂鼠标绑定 `plugin.open_editor` 时，双击已放置的设备可按需启动实例并请求打开容器。若打开失败，请在检查器中核对该实例。关闭窗口后设备继续运行。引擎重启后，若目录为空，主动打开已停止的设备会触发静态查找并读取扫描缓存。启动前会核对已保存的格式、类和指纹。如果缺少类信息，请在设置中检查插件目录并扫描模块。扫描不会修改工程保存的指纹。若插件二进制文件已改变，请恢复匹配的版本或显式替换设备。检查器收起时，桌面仍会提示宿主故障。请先核对故障组，再重新启动。

在轨道的**检查器 → 插件设备**中找到目标设备。选择**启动插件链…**可同时启动相邻、已启用且尚未托管的设备，选择**单独启动…**则只启动该实例。检查器会显示启动进度、错误和发生故障的组。**停止整组**只针对显示的代次，停止该组的所有实例。对于已故障的组，此操作会清除降级状态。打开检查器或恢复布局都不会申请启动。

使用 CLI 时，逐条发送请求，将示例中的修订号、实例和代次替换为当前值。启动、停止和重启只改变会话，不进入工程历史。对于已故障的代次，最后两条例子二选一。

```json
{"op":"list_plugin_hosts"}
{"op":"control_plugin_host","revision":42,"action":"start","instance":"fx","isolated":false}
{"op":"control_plugin_host","revision":42,"action":"stop","instance":"fx","generation":7}
{"op":"control_plugin_host","revision":42,"action":"restart","instance":"fx","generation":7}
```

- 引擎启动的桌面默认信任本机插件。通过已验证的桌面连接查找、扫描、启动、重启或打开编辑器时，Velto 不弹确认框，重新启动后也一样。单独连接的 GUI 和 CLI 启动原生宿主需要本机确认或匹配的已记忆决定。客户端标签不能证明桌面身份。原生代码以你的账户权限运行。独立进程可限制崩溃影响，不提供沙箱。系统权限与厂商许可照常生效。查找结果、工程文本、历史、脚本和布局都不能授权执行。MCP 可以读取状态。脚本、事务和预览无法控制宿主。
- 轮询 `list_plugin_hosts`，直到 `busy` 为 false。分别查看 `formats.vst2`、`formats.vst3` 和 `formats.clap`。修复桥接库后刷新状态。`format_diagnostics.vst3` 在加载代码前报告文件缺失、架构不符或缺少 ABI 导出。`error_kind` 区分请求被拒绝、启动失败和宿主故障，详情见 `error`。`available` 表示至少一种格式可用。`hosts` 列出各轨道、代次、采样率、以帧计的延迟、错过期限的次数和实例。各实例包含 `instance`、`format`、`plugin_id`、`class_id`、`editor_supported`、`module_id`、`fingerprint`、原生延迟 `latency_frames`、`instrument`、`editor_open`、`editor_focused`、`text_input` 和 `editor_metrics`。只能打开当前代次的界面。关闭编辑器后宿主继续运行。公开响应不含按键事件或原生句柄。在 `inactive` 中查看已启用但没有处理进程的实例。可在检查器或容器的**参数**页搜索。原生参数的启动值为只读。编辑映射字段或创建自动化之前，请核对该参数当前可用的能力。
- 默认分组包含选中设备和相邻的已启用、尚未托管的设备。若要拆分插件链，先用 `isolated: true` 启动中间插槽。乐器必须位于第一个插槽。只有带音频输入的 VST2 乐器才能与媒体片段或传入音频共用轨道。连接了侧链或辅助输出的插入位会独立运行。请分别启动相邻设备。停止任一成员即撤销整组权限。可指定代次以防误停新进程。旁通、不兼容的移动、外部重载和切换工程会使受影响的绑定失效。在已就绪的效果器组前插入乐器时，整组可以一起后移。只有轨道、槽位、顺序、模块身份、状态和路由仍匹配时，Velto 才会保留运行中的分组。
- 在实时图中，每个工作进程在原生延迟之外增加 1024 帧。计划替换所占插槽的预留延迟，并遵守现有路由上限。缺失输出时使用对齐的干声，乐器则输出静音。输入溢出、持续超时、工作进程故障或插件报告配置变化时，引擎会撤下工作进程。在 `failed` 中查看保留的延迟与降级方式 `fallback`（`dry` 或 `silence`）。可重试同一组，或停止该组以清除降级状态。离线导出需单独授权。托管处理器不代表具备 Warp 或保音高能力。
- 对于 VST3，请将匹配的 `velto_vst3.dll` 安装到引擎所在目录。工作进程会拒绝旧版桥接库和大小不兼容的数据块。工作进程恢复版本 1 的组件数据流和可选控制器数据流，逐字节核对回读结果。每个实例报告 `state_version`（首次保存前为 null）和 `state_history`。值为 `notified_gestures` 时，已获授权的编辑器可以提交[通过校验的编辑](plugin-history.zh.md)。值为 `unavailable` 时，编辑只在本次运行中有效。对于插件未上报的编辑，请检查 `can_save_state`，并在关闭宿主前[手动保存快照](plugin-history.zh.md)。

受管桌面关闭前会检查插件状态。若显示实例和阻塞阶段，可选择保持打开，先在检查器保存该插件的音色，再保存工程。也可以再次检查，或只关闭工作室，由引擎复核并保留无法安全释放的状态。`stage=readback` 表示回读状态有变化、读数不稳定或核实失败。`stage=exit` 表示停止请求已发出，仍在等待工作进程真正退出。最后一位参与者离开后，已核实的组可分别退出。其他组有未保存的音色、无法核实的状态或仅存于内存的恢复快照时，请在**设置 → 会话**中重新打开原会话进行检查。

### 本机确认与文件身份

在 Windows x64 上，引擎启动的桌面仍可通过已验证的直接请求访问插件。符合条件的独立本机 GUI 或 CLI 请求会显示原生对话框，可选**拒绝**、**仅允许本次**或**信任此插件，不再询问**。最后一项适用于实时加载和打开编辑器，包括符合条件的 ARA 请求。混合插件链会对每个未信任的身份分别询问，拒绝其中一项会丢弃所有待保存的选择。已取消的 ARA 启动不会新增记录。离线导出、快捷键转发和自动保存状态仍需分别授权。

在**设置 → 插件 → 已信任的本机插件**中选择**查看已信任的插件**。核对路径、格式、类和 SHA-256 后，选择**撤销信任**。撤销会影响后续审批和尚未完成的复核，正在运行的实例保持打开。只有已验证的桌面端可以调用 `list_plugin_trust`，或把当前条目的不透明 `id` 传给 `revoke_plugin_trust`。两者都返回 `entries`。受管会话还要求全局 `plugins` 和 `files` 权限。这两项操作都不改变工程修订号和撤销历史。没有命令可以授予长期信任。

[信任记录](../engine/src/plugins/trust.rs)按 Windows 用户和设置路径隔离。模块、路径、类、格式或指纹变化后需重新确认。无法核验文件或信任存储时，只能做单次决定。已有决定不会给脚本、动作、嵌套请求或远程参与者授予权限。

### 工作进程启动

一个待审批请求最多可预留一个[空工作进程](../engine/src/plugins/host/ipc/prewarm.rs)，保留时间不超过 3 秒。审批前子进程收不到插件、恢复点或音频映射。领取最多等待 4 毫秒。引擎在领取前后及冷建后重新核对工程、源文件、权限和有序设备链。预留失败或过期时，可在 `Start` 前新建进程。失效请求会被拒绝，已发出的启动不会重试。重启在批准后才读取保存的恢复点。

每个槽位都要[锁定并检查主文件](../engine/src/plugins/host/worker/binaries.rs)。只有在同次启动中，文件仍被锁定且路径、格式、稳定卷标识和文件标识都一致时，才可共用摘要。每个槽位仍需核对自己的批准指纹。VST3 和 ARA 在创建返回后检查模块身份，无法保证在 SDK 加载器初始化之前完成检查，也不核验相邻库或包内依赖。

## 在桌面端定位已打开的编辑器

只有[通过验证的桌面连接](../engine/src/session/plugin_editor.rs)可以发送 `place_plugin_editor`。引擎核对存活的桌面进程、工程修订号、实例、宿主代次、当前插件链及已获准打开的编辑器。显示编辑器还要求工程文本有效。

[显示区域](../protocol/src/editor_surface.rs)用物理像素描述视口。`x` 和 `y` 以主窗口客户区左上角为原点，均不得为负。右边界和下边界均不得超过 65,535。视口可见时，`width` 和 `height` 必须为正。可选的 `scroll_x` 和 `scroll_y` 指定视口左上角在编辑器完整客户区内的位置，均默认为零，取值范围为 0–16,384 像素。矩形和偏移量已包含 DPI 缩放。容器缩放倍率通过 `scale` 单独传递，范围为 0.25–8。用 `visible: false` 隐藏视图并保持打开，用 `surface: null` 恢复独立窗口。

回复中的 `pending: true` 只表示请求已入队。请在 `list_plugin_devices` 的 `editors[instance]` 下核对当前 `generation`。`pending` 和 `error` 表示编辑器操作的状态。要确认定位完成，请等待后续报告同时显示 `editor_open: true`、`placement_pending: false` 和 `placement_error: null`。桌面端会丢弃过期回复，并在请求聚焦前再次核对当前可见的目标区域。[引擎](../engine/src/plugins/host/placement.rs)为每个实例保留一条可替换的待处理定位请求，丢弃过期移动，并在已验证连接断开时请求恢复独立窗口。定位不会授予编辑器访问权，也不会改变工程历史。

[工作进程的界面线程](../engine/src/plugins/host/worker/placement.rs)核对工作室进程、窗口类及标题。工作进程保留 VST2、VST3 或 CLAP 编辑器的外框和子窗口，用 DWM 隐藏外框，并通过 [Windows Graphics Capture](../engine/src/plugins/host/worker/capture.rs) 只采集该外框。公开接口无法通过屏幕坐标、进程 ID 或窗口句柄指定采集来源。内嵌失败时，工作进程会尝试恢复独立窗口，保持处理器运行。若工作进程控制通道中断，则按宿主组故障处理。

桌面端为每次开窗及每种完整客户区尺寸创建[专用共享内存](../local/src/editor.rs)。可见区域的 `surface.stream` 包含 16 字节的随机 `nonce`、`width` 和 `height`。每边为 1–16,384 像素，单帧最多 16,777,216 像素，桌面端所有帧槽合计最多 256 MiB。在 CPU 路径上，采集线程逐行读回 D3D11 的 BGRA 数据，只保留最新一帧。[桌面端](../ui/src/wrapper/texture.rs)将更新上传到 egui 纹理，在本地完成移动、裁剪和图层合成。

适配器匹配时，Windows Graphics Capture 可将共享 D3D11 纹理发布到 [DX12 桌面端](../ui/src/wrapper/texture/gpu.rs)，桌面端将其复制到自己的图像。最多 32 个 GPU 槽位共用 256 MiB 预算。槽位占用达到 250 毫秒后回退到 CPU 传输。只有尚未读取的帧可以回收。退役后若没有 CPU 帧，桌面端会先绑定新的 CPU 流，再接受输入。适配器不兼容或渲染器不可用时使用 CPU 传输。

布局完成后，桌面端检查命中图层、裁剪、滚动和焦点。[输入转发模块](../engine/src/plugins/host/worker/relay.rs)核对前台工作室窗口，只向已验证的外框及其同线程子窗口发送按键、指针、滚轮和文本等本地窗口消息。失焦或 128 个事件的队列溢出会取消待处理输入。这些事件不会注入系统输入队列。

对于已获准打开的视图，`editor_metrics` 可报告裁剪前完整客户区的 `width` 和 `height`（各为 1–16,384 物理像素）、`dpi`、请求的 `scale` 和 `scale_status`。状态值为 `unrequested`、`applied`、`unsupported` 或 `error`。即使不支持缩放或缩放失败，编辑器也可保持内嵌。容器倍率或桌面 DPI 变化时，工作进程会请求 VST3 和 CLAP 缩放内容。VST2 自行确定尺寸。[插件容器](plugin-wrapper.zh.md)根据实测尺寸安排布局和滚动区域。

## 检查乐器信号

在**检查器 → 插件设备**中，找到正在运行的乐器，展开**乐器信号**。使用 `list_plugin_hosts` 时，请查看 `hosts[].instances[]` 中对应乐器的 `signal`。这份只读快照结合了当前编排和最近一次播放状态报告。若无法解析路由，请查看顶层的 `routing_error`。

1. **核对音符来源。** 在 `signal.sources[]` 中找到乐器轨或对应声部。查看 `signal` 中的 `playing` 和 `beat`。每个来源的 `notes_at_beat` 统计播放头处的编排音符，包含起始拍，不含结束拍。计数为零时，播放头可能正处在音符之间的空隙。请查看 `next_note_beat`，循环时还可通过 `notes_in_loop` 查看与循环区间重叠的音符数。这些计数未考虑延音、复音数限制和处理延迟。
2. **单独核对实时输入。** 如果输入跟随选中轨道且 `selected_target` 为 false，请选中该乐器已启用的来源轨。轨道选择不影响编排播放。请核对声部的 MIDI 通道和输出编号（`output_pair`）。声部的 `live_channel_override` 用于覆盖实时输入的通道。
3. **沿路由检查输出。** 从来源轨经下游轨道到主输出，检查静音、独奏、增益、主路由和已启用的发送。对照轨道峰值与主输出峰值，再检查设备输出通道和 `audio_error`。`audible` 标志描述路由状态。主输出峰值也可能来自其他来源。

请对照同一宿主组（`hosts[]`）在两次报告中的以下累计值，确保 `generation` 相同。更换工作进程后会重新计数。

| 宿主组字段 | 计数增加的含义 |
| --- | --- |
| `queued_arrangement_note_ons`、`queued_live_note_ons` | 工作进程的输入队列已接收起音事件，两项分别统计编排和实时输入。入队无法证明插件已处理事件或发出了可听的声音。 |
| `misses` | 提交输入失败，或到期的输出区间不完整。一次未命中可能影响多帧。 |
| `late_output_frames` | 这些输出帧在截止时仍不可用。处理图会用静音补齐缺失的乐器输出。宿主组的 `latency_frames` 等于各插件原生延迟之和加上 `pipeline_frames`（1,024 帧）。迟到的帧数不会计入该延迟。 |

实时输入短音时，若在首个处理片段前已正常松键，Velto 会在该片段保留起音，在下一片段安排释放，停播时也一样。显式取消可能丢弃尚未处理的起音。松开最后一个键后，空闲的前台输出流会等回调处理完剩余事件和尾音再关闭。显式移交设备时仍会释放输出流。

前台或实时会话停播时，如果运行中乐器的原生编辑器已获准打开，在其中按下鼠标左键可请求启用输出。内嵌和独立模式共用工作进程的同一个窗口。[鼠标观察器](../engine/src/plugins/host/worker/mouse.rs)只在该工作进程的界面线程上检测可见窗口及其子窗口中的按下事件。点击任何控件都可能触发短时处理，包括本身不会发声的控件。仅打开编辑器、聚焦或悬停不会触发处理。工作进程按代次发送合并后的活动信号，不传递鼠标坐标或窗口句柄。

是否试听音符由插件决定。Velto 保持播放头不动，不会因点击而发送 MIDI，因此 `queued_live_note_ons` 可能保持不变。试听沿用现有输出路由。除设备启动时间和路径延迟外，处理时长至少为两秒。若插件报告的尾音更长，则按尾音时长处理，最长 30 秒。[按住鼠标且编辑器保持鼠标捕获](../engine/src/plugins/host/worker/pointer.rs)时，可在 30 秒内延长处理时间，每 250 毫秒最多一次。延长时只更新剩余处理时间，多次请求的时长不会累加。输出因空闲关闭后，只有再次按下鼠标左键才能重新打开。若琴键仍然无声，请核对插件自身的试听设置和输出总线。使用其他线程的厂商窗口可能无法触发这种唤醒。

## 使用 VST2 设备

请[查找插件](plugin-discovery.zh.md)，只扫描你信任的 Windows x64 DLL。扫描会运行模块代码并创建一个 VST2 实例。Velto 不提供 x86 桥接。

### 查看布局诊断

1. 在**设置 → 插件**中查看**上次扫描**和**声明的声道数（输入 / 输出）**。`list_plugins` 通过模块的 `scan.declared_io.inputs` 和 `scan.declared_io.outputs` 返回原始声道数。零是插件实际报告的数量，**未知**表示记录中没有声明。即使 `scan.outcome` 为 `unsupported_layout`，Velto 也可能已经识别出处理器。
2. 如果旧版宿主因声道数超限或乐器带有音频输入而拒绝了模块，请在对应行选择**重新验证**。如果缺少 ID 或指纹，请先选择**查找插件**。重新验证会用当前 `id` 和 `fingerprint` 发送 `scan_plugin` 请求。刷新目录会保留旧的拒绝记录。新扫描消除错误前，仍无法新增设备或启动实例。新扫描失败后，界面会显示**重新扫描**。延长超时时限无法修正无效的声道数。
3. 单独查看**宿主预检**。它会检查目录条目和对应格式的宿主是否可用。**可在浏览器中另选**的提示不会更改原设备及其状态。需主动选择建议的关联格式才能使用。扫描成功或预检通过都无法确认实例能否启动或发声。

### 核对声道和角色

[工作进程](../engine/src/plugins/host/vst2/mod.rs)会核对已获准加载的路径和指纹，打开 `VSTPluginMain` 或旧版 `main` 入口，再核对实例的 `uniqueID` 与所选类是否一致。不匹配时整组启动失败。请使用单个非 shell 处理器，插件须声明支持 32 位浮点替换处理并提供相应的回调函数。

- **声道。** VST2 声明的输入声道数可为零或正数，输出声道至少一个。Velto 将各方向的相邻引脚两两配对。单声道输入或奇数个输入中落单的末路接收 `(L + R) / 2`。未连接的输入为静音。单声道输出或落单的末路输出会复制到左右两侧。
- **示例。** 假设某个处理器声明了 3 个输入声道和 5 个输出声道，则有 2 条输入总线和 3 条输出总线。第 3 个输入声道接收侧链 1 的左右声道均值。第 5 个输出声道同时送到辅助输出 2 的左右两侧。在 `list_plugin_hosts` 的 `hosts[].instances[]` 中，可将运行时的 `declared_io` 与总线数 `audio_inputs` 和 `audio_outputs` 对照。各方向的总线数均为对应声道数除以二后向上取整。
- **角色。** 即使有音频输入，带合成器标志或归入合成器类别的插件仍按乐器处理。工作进程也将零输入处理器视为乐器。乐器必须占据首个插入位且能接收 MIDI。明确拒收 MIDI 会导致启动失败。若答复为未知，插件须带有合成器标志、归入合成器类别或主动请求 MIDI。先将乐器放到没有媒体片段和传入音频的源轨道上。若运行中的 VST2 乐器报告了输入总线，再添加媒体或向它路由音频。没有音频输入的乐器必须留在源轨道上。Velto 会将编排音符和实时音符与到达首个插入位的音频对齐，并跳过轨道内置的合成器。三声部示例见 [FL Studio VSTi Multi 配置](fl-studio.zh.md)。

### 控制运行中的实例

- **参数。** Velto 允许 VST2 插件声明 0 至 4,096 个参数。只要声明了参数，就须提供读取接口。`plugin:fx:vst2_0` 指向实例 `fx` 的第一个参数。后缀是从 0 开始的十进制索引。启动值只读。用 `edit_curves` 编辑 0 到 1 的归一化值之前，请先检查实例 `parameters` 中的 `automatable`。只有 `declared_automatable` 为真且插件提供写入接口时，才能使用自动化。VST3 适配器映射不能用于 VST2。
- **时序。** 工作进程在参数变化处拆分处理块，按偏移应用各个值。VST2 时钟会按绝对工程帧、速度渐变和该级输入延迟确定位置。停播时位置保持不变。插件不能控制 Velto 的播放或向 Velto 回传 MIDI 事件。
- **编辑器和状态。** 若 `editor_supported` 为 true，可打开运行中实例的 Win32 编辑器。插件自行处理按键。停止宿主前，请检查 `can_save_state` 并显式[保存状态](plugin-history.zh.md)。VST2 编辑器中的手势、失焦和关闭窗口都不会自动保存更改。工作进程按程序参数而非整库保存时，只有精确回读确认后才会保留临时曲线写入前的底值。读数变化或中途收到编辑器通知都会使原记录失效，此时状态校验可能拒绝撤销。

## 使用 CLAP 设备

三种格式共用[插件管理器](plugin-discovery.zh.md)、检查器和宿主控制。启动时，引擎固定 CLAP 格式、原始描述符 ID、路径和二进制指纹。工作进程会复核二进制文件和所创建实例的 ID。若不匹配，整组启动失败。

- **音频端口。** 接线使用按枚举顺序排列的[端口序号](../engine/src/plugins/host/clap/ports.rs)。每个方向的端口 ID 必须有效且互不重复。有端口的方向必须将 0 号端口标为唯一的主端口。必须有主输出。即使未接线，端口也只能是单声道或立体声，若指定了类型，须与声道数相符。工作进程使用 32 位采样，单声道输入取左右均值，单声道输出复制到左右两侧。未接线的输入为静音，未接线的输出丢弃。
- **音符。** 效果器有音频输入，不能有音符输入。乐器没有音频输入。所有声部共用首个兼容的音符输入。CLAP 音符支持端口序号 0–32767，MIDI 1.0 支持 0–65535。若该端口两者都可用，除非端口偏好 MIDI，否则使用 CLAP。音符输入超过 65536 个、音符端口 ID 无效或重复、存在音符输出，或乐器没有兼容的音符输入时，宿主会拒绝启动。不支持逐音符调制。插件请求改变配置时会撤下整组，需显式启动新组。
- **编辑器。** 当 `editor_supported` 为真时，在检查器中选择**打开原生编辑器…**，打开该运行实例的界面。工作进程把 [CLAP Win32 视图](https://github.com/free-audio/clap/blob/main/include/clap/ext/gui.h)嵌入自己的窗口。聚焦和关闭只对同一宿主代次有效。正常关闭后实例继续运行。一个工作进程可保留最多两个符合条件的隐藏 CLAP 视图，最长 30 秒。重开时需为同一实例重新取得许可。取消、交接失败、重载状态或拆除实例都会销毁视图。插件自行处理按键。若插件只提供独立浮动窗口，请使用通用参数页。停止宿主前请显式保存状态。
- **参数。** 在曲线编辑器中选择**插件参数**。例如，`plugin:fx:clap_42` 使用十进制 ID 42。[参数扩展](https://github.com/free-audio/clap/blob/main/include/clap/ext/params.h)提供启动值和范围。检查器和 API 使用 0 到 1 的归一化值。工作进程将调度值转换为原生单位，对步进值截去小数部分。隐藏和只读参数无法接收自动化。格式不匹配、ID 未知或参数无法自动化时，引擎会拒绝请求。
- **状态。** 若 `state_history` 为 `"explicit_capture"`，可在运行中的实例上选择**保存插件状态**，或从本机 CLI 发送以下请求。请使用当前显示的修订号和代次。工作进程暂停处理并连续两次读取[单路状态流](https://github.com/free-audio/clap/blob/main/include/clap/ext/state.h)。两次字节一致且不超过 64 MiB 时，变更作为一步进入[共享历史](plugin-history.zh.md)。重复保存相同状态不会增加撤销步骤。恢复时先检查原状态，再复核加载后的字节。检查失败会保留原工程。没有可用状态流时，无法保存状态或执行经验证的重启。
- **离线。** 每次尝试都需单独授权。Velto 要求插件提供 [clap.render](https://github.com/free-audio/clap/blob/main/include/clap/ext/render.h) 并接受离线模式。缺少扩展、强制要求实时运行或拒绝离线模式时，本次尝试失败。

```json
{"op":"control_plugin_host","revision":42,"action":"save_state","instance":"fx","generation":7}
```

## 连接辅助总线和恢复故障组

在**混音台**中，找到发送轨道的通道，打开**发送与插入**。路由端口始终显示在底部。混音台较矮时，滚动通道即可找到输出选择器。每条发送都有一个来源和一个目标。选择**辅助输出**可从已放置插件的插入位取出信号，跳过后续插入位和推子。可选一条轨道接收返回信号，也可以选择另一个插入位的侧链。送到同一输入的多条发送会在该处相加。使用[路由命令](guide.zh.md)预览、提交或撤销这些编辑。

- **查看布局。** `list_plugin_hosts.hosts[].instances[]` 中的 `audio_inputs` 和 `audio_outputs` 表示总线数，包括该方向上存在的 0 号主总线。辅助编号必须为正，且小于对应方向的总线数。调用 `get_context` 并指定 `fields:["graph"]`，查看各连接的 `input_bus` 和 `output_bus`，即可核对实际接线。[侧链选择器](../ui/src/patchbay/sidechains.rs)排除共享乐器。**离线输入**只预留连接，不加载插件。编辑时，Velto 会对照运行组或故障组的已知布局检查编号，启动时再核对原生布局。
- **只接主路和最后一对。** 假设插入位 `drums` 上的 VST2 乐器声明了 64 个输出声道。32 条总线中，主输出（声道 1–2）留在设备轨道。要接出声道 63–64，选择 `drums:31` 作为发送来源。若使用共享乐器，直接给第二个声部分配 OUT 32，点击**应用声部**即可创建这条发送。辅助总线 1–30 留空，工作进程只需传回一路辅助信号。
- **核对 VST3 协商结果。** [桥接库](../engine/src/plugins/host/native/bus_plan.h)检查每条音频总线的声明（1–64 个声道，扬声器布局须匹配）。主通路和选中的总线必须能协商为立体声，不能是控制电压总线。未选中的总线保留原有布局，保持停用。VST3 乐器要求零音频输入且有事件输入。只启用第一条事件输入，请使用它声明的通道，最多 16 个。事件输出保持停用。
- **启动失败时**查看 `error`。若输入或输出不可用，对照当前布局核对方向和编号。若 VST3 声明检查、立体声协商或启用失败，检查插件的总线类型和声道布局。
- **存储空间不足时**先确认哪项预算超限。若共享内存映射超过每个工作进程 64 MiB 的预算，请减少接通的不同总线数。每个实例另有 64 MiB 预算，按格式用于 VST2 引脚缓冲区和指针表、CLAP 辅助端口数据和缓冲区，或 VST3 总线方案。未接线的原生端口也占空间。原生端口超出预算时，请选择声明端口较少的布局。
- 更改已连接的总线集合会停止受影响的插件组。编辑或撤销后需重新申请启动。调整增益、为同一已启用输入更换信号源时可继续使用原进程。设备旁通、缺失或故障时，辅助返回保持静音。故障时主通路上的效果器保留对齐的干声，乐器保持静音。其他组保留各自的授权。
- 插件组发生故障时，查看 `failed[].restartable`，选择**重新启动整组…**，或用组内一个实例及显示的 `generation` 发送 `restart`。引擎会复核组成员、位置、原模块路径、指纹、类和当前恢复点。替换进程必须使用新代次、保持相同布局并通过状态回读验证。对于 VST2，原始声道数和乐器角色也必须一致。从单声道改为双声道时，虽然仍只占用一条总线，检查也会失败。拒绝授权、请求过期、数据流缺失或握手失败都会保留降级状态。选择**停止整组**会丢弃降级状态并取消待处理的重启。
- 恢复使用当前已保存的组件数据和可选的控制器数据，未保存状态时则恢复并校验原始启动快照。会话在内存中保留私有副本，重启后仍可撤销首次手势。每组初始快照总计不超过 256 MiB。未保存的更改、编辑器授权、按键匹配和处理队列不会转移。设备缺少已验证的恢复点时，需主动停止后重新启动。引擎不会自动重试。

### 读取路由能力

用 `list_capabilities` 查看[路由接口约定](../engine/src/automation/mod.rs)。用 `list_plugin_hosts` 查看运行中实例的实际布局。

| 字段 | 含义 |
| --- | --- |
| `plugin_hosts.formats.<format>` | `dynamic_buses: true` 表示总线数取决于实例。`bus_layout` 的取值为 `vst2_pin_pairs`、`vst3_negotiated_buses` 和 `clap_audio_ports`。VST2 还报告 `final_unpaired_pin: "mono"`。 |
| `plugin_hosts.formats.clap` | `main: "stereo_f32"` 描述宿主通路，`native_audio_channels_per_port: [1, 2]` 描述插件端口。`notes` 的值为 `first_compatible_clap_note_or_midi1_input_for_instruments`。 |
| `plugin_hosts.routing` | `auxiliary_address: "positive_u32"` 表示编号格式。`transport: "routed_buses_only"` 表示只传输接通的辅助总线。`realtime_budget: "host_validated"` 表示由宿主核对预算，即使编号都有效，所需空间过大时也会拒绝。 |
| `plugin_devices.instrument_parts` | `output: "positive_u32"` 和 `owner_output: 1` 描述 OUT 编号规则。`channels: 16` 限制可分配的不同 MIDI 通道数。 |

## 排查单个 VST3 实例的故障

在**检查器 → 插件设备**中核对实例、宿主代次、失败阶段和十六进制标志。`list_plugin_hosts` 返回的 `diagnostics[]` 每项都带有 `track`、`instance`、`generation`、`class_id`、`fingerprint`、`stage`、`reason`、`flags` 和英文 `message`。`flags` 是变更位的组合，零表示没有记录到变更位。如果重启在通过准入检查前失败，`generation` 标识本次失败的尝试，`retry_of` 标识保有恢复点的原故障组。再次尝试时使用 `failed[]` 中的代次。其他情况下 `retry_of` 为空。`format_diagnostics` 单独说明各格式的宿主是否可用。诊断不授予权限。启动失败的实例可能没有可恢复的组。

仅参数标题改变时，宿主按参数 ID 刷新名称并保留启动值。时序或总线变更会触发复核。能确认原配置时，工作进程继续运行。若延迟或尾音长度改变、接线无法确认、参数映射改变、收到未知标志或插件请求重新加载，先检查接线、自动化和上次保存的状态。仅对可重启的故障组使用**重新启动整组…**。重启可能丢失未保存的音色，宿主不会自动重试。无法从旧版通用错误推断当时的变更标志。

## 构建可选桥接库

[启动脚本](../tools/Velto-Bridge.ps1)和 [x64 桥接库检查](../engine/src/plugins/host/bridge.rs)都要求 ABI 9 按名称导出四个函数，即使不显示编辑器也一样。DLL 必须导出 `velto_vst3_api`、`velto_vst3_abi_9`、`velto_vst3_editor_window_v2` 和 `velto_vst3_editor_scale_v1`。[工作进程](../engine/src/plugins/host/native.rs)还会验证加载后的 API 表。桥接库必须提供缩放入口。厂商编辑器即使不支持缩放，也可以内嵌。

**请用当前源码重新编译并部署旧版桥接库**。现在每条 24 字节的音符记录都包含声部槽位、起音 ID 和表情值。只检查大小无法识别旧布局。请配套部署引擎和工作进程。工作进程在打开共享内存前会确认 IPC 版本为 22，并核对映射大小是否完全匹配。

常规 Cargo 构建无需 SDK。`Start-Velto.ps1` 默认在 Cargo 构建的引擎旁查找配套的 `velto_vst3.dll` 和 `VST3-SDK-LICENSE.txt`。脚本会检查 DLL 的 x64 格式和必需的导出函数，只有工作进程会加载 DLL。两份文件通过检查后，即使没有 SDK 也能复用。构建桥接库时，启动脚本优先使用显式设置的 `$env:VST3_SDK`。未设置时，共享 SDK 的默认位置为 `$env:LOCALAPPDATA\Velto\SDKs\vst3sdk-3.8.1-build-84`。

脚本将这两个文件、版本一致的程序和同目录中受支持的 MSVC 运行库 DLL 一起打包到 `target/use`。若无法准备桥接库，脚本会发出警告，发布时略过这两个文件。VST2 和 CLAP 仍可用。`-UseExisting` 会校验已发布的文件，跳过桥接库准备步骤。要添加或更新桥接库，请去掉这个选项后重跑原命令。

从源码构建需要 MSVC x64 和 CMake 3.25 或更高版本。在 Velto 仓库根目录运行一次安装脚本，新工作树即可复用这份 SDK。新工作区只附加 Velto，不要将外部 SDK 登记为额外仓库。

```powershell
.\tools\Install-VeltoVst3Sdk.ps1
```

如果本机已有 SDK，可改用以下命令离线复制。脚本会复制固定的 Git 修订，原 SDK 保留在原位。

```powershell
.\tools\Install-VeltoVst3Sdk.ps1 -Source .\target\vst3sdk
```

只需 SDK 根仓库和 `base`、`cmake`、`pluginterfaces`、`public.sdk` 四个子模块，无需下载 `doc`、`tutorials` 或 `vstgui4`。[CMake 工程](../engine/src/plugins/host/native/CMakeLists.txt)会核对这五个 Git 修订。此后启动脚本即可自动构建桥接库。

若要手动构建，请使用未占用的构建目录，将桥接库和许可证安装到 `target/debug` 中匹配的引擎旁。第一行选择共享默认目录。如果已将 `$env:VST3_SDK` 指向其他通过验证的安装目录，请跳过第一行。

```powershell
$env:VST3_SDK = Join-Path $env:LOCALAPPDATA "Velto/SDKs/vst3sdk-3.8.1-build-84"
cmake -S engine/src/plugins/host/native -B target/vst3build -A x64 "-DVST3_SDK=$($env:VST3_SDK -replace '\\','/')"
cmake --build target/vst3build --config Release --target velto_vst3 -j 1
cmake --install target/vst3build --config Release --prefix target/debug
```

Rust [控制测试](../engine/src/plugins/host/ipc/tests.rs)使用专用测试子进程，编译时排除原生加载器和处理线程。[鼠标测试](../engine/src/plugins/host/worker/pointer.rs)模拟短按、失去鼠标捕获和超时。[几何测试](../ui/src/wrapper/geometry/tests.rs)模拟移动、遮挡和滚动。构建和握手成功无法证明插件兼容性、实际期限、输出质量或真实显示器上的编辑器行为。

## 为什么分块边界决定选型

[Graph](../engine/src/audio/graph.rs) 定义了 `BLOCK = 128`。[Device::write 和 Playback::mix](../engine/src/audio.rs) 可能把一次设备回调分成多块，遇到循环点或工程末尾还会继续切分。例如，一段 128 帧的区间在第 96 帧结束后回到循环起点，就有**两个起始位置**。前 96 帧沿用原位置，后 32 帧从循环起点开始，事件偏移量也要重新计算。

| 问题 | [plughost 0.7.0](https://github.com/emulette/plughost/blob/v0.7.0/README.md) | SDK 3.8.1 配合 Velto 工作进程 |
| --- | --- | --- |
| 能否直接先提交 96 帧再提交 32 帧？ | [RealtimeEndpoint](https://docs.rs/plughost/0.7.0/plughost/struct.RealtimeEndpoint.html) 要求每次调用使用固定帧数。长度不符会触发回退和重新同步。同步分块接口只能在回调之外使用。 | 接口允许。[Steinberg 区分了](https://steinbergmedia.github.io/vst3_dev_portal/pages/FAQ/Processing.html)激活期间固定的帧数上限与每次调用的 `numSamples`。可按 128 帧上限准备，两次分别提交各自的长度和上下文。 |
| 谁负责隔离插件链？ | 每条 [Chain](https://docs.rs/plughost/0.7.0/plughost/struct.Chain.html) 独占一个辅助进程。拆成多条链就能隔离其中一个插件。实时端点使用[共享内存](https://github.com/emulette/plughost/blob/v0.7.0/crates/plughost-core/src/ipc/shared/realtime.rs)，来不及处理时直接回退，无需等待。 | Velto 要负责进程监管、内存映射、截止时间和回退。默认整条链共用一个工作进程，按需为单个实例分配独立进程。 |
| 如何计算延迟？ | `start_realtime` 返回链本身的延迟加上 `latency × quantum` 帧。连续集中提交多块时，需要预留足够的块数。[Transport](https://docs.rs/plughost/0.7.0/plughost/struct.Transport.html) 描述块的起始位置，循环跳转由调用方处理。 | Velto 可以按连续帧区间调度，无须依赖一次回调切出了多少片段。每次跨进程仍有时间开销。 |
| 发生故障或时序变化后能保留什么？ | 在进程正常时获取 `snapshot`。`recover_realtime` 把端点迁移到新辅助进程。未保存的状态可能丢失。收到 VST3 延迟变更通知后，必须显式重新同步才会采用新延迟。 | Velto 要恢复两份状态流、拒绝过期结果并替换已完成延迟补偿的图。这样实时与导出工作进程能复用同一套恢复策略。 |
| 编辑器提供哪些能力？ | 辅助进程自行打开窗口、调整大小，并可报告 HWND。[Windows 实现](https://github.com/emulette/plughost/blob/v0.7.0/crates/plughost-helper/src/editor/windows.rs)处理显示器 DPI 变化。 | Velto 负责原生窗口、消息循环、焦点、DPI 和资源释放。 |

plughost 能节省大量工作，也支持 CLAP。把这两个片段拼成一个固定块会隐藏第二个播放位置。每次遇到短块都补齐则会让插件状态多推进若干帧。如果适配层能保留跳转点、限制集中提交时的额外延迟，并在恢复时避免阻塞回调，可以重新考虑 plughost。即使在同步工作进程外再加一层队列，仍需自行制定调度和故障处理策略。

## 把原生接口限制在工作进程内

由独立且受信的扫描进程发现插件。启动前，根据扫描结果确定处理器类 ID 和选定模块。默认每条有序链分配一个工作进程。要隔离 A → B → C 中的 B，就拆成三个进程，把三段延迟全部计入预算。发生故障后，未受影响的链应继续运行。引擎、界面和脚本工作进程都不得加载插件代码。

例如，在 48 kHz 下配置为提前两个 128 帧的块提交，一个工作进程会增加 256 帧（5.33 毫秒）延迟，串联三个则会增加 768 帧（16 毫秒），还要另加插件自身的延迟。这是根据调度参数推算的结果。实际需要的调度余量和未按时完成的次数仍需测量。

对于 VST3，Rust 工作进程调用带版本号的 C 函数表。传递结构体大小、固定位宽的计数、不透明的本地句柄，以及由调用方持有、容量和生命周期明确的内存区间。SDK 指针、内存分配、引用计数和异常处理都留在 C++ 内部。返回状态码和长度受限的诊断信息。两侧都要校验数据布局。不得把句柄、指针或 C++ 对象作为协议数据发送。

| 工作进程调用组 | 输入和结果 |
| --- | --- |
| 创建、配置、释放 | 解析已获授权的类，协商总线、采样格式、采样率（Hz）、最大帧数和模式。返回本地句柄与各项上限，或在激活前报告失败。停止处理后由持有资源的线程释放。 |
| 状态、参数、视图 | 在主线程交换大小受限的状态数据、参数元数据和编辑手势。在本进程内挂接或移除视图。明确报告不支持或状态无效的错误。 |
| 处理 | 工作进程的处理线程在单次调用内借用准备好的缓冲区、事件和参数区间、帧数及上下文。报告有上限的输出计数和状态。调用结束后不得保留借用的指针。 |

## 分开控制通道和实时通道

1. 扫描、启动和重启时，引擎会核对请求来源及模块身份。离线导出另需本机确认。另行核对调用方的动作权限和 MCP 可见性。[脚本权限](automation.zh.md)和进程隔离都无法为原生代码提供安全沙箱。工程、预设、模板、布局和脚本均无权批准模块。预览不得触发原生插件的副作用。
2. 通过私有控制通道协商版本和容量，传递生命周期、状态、编辑器请求和诊断信息。每个请求都对应会话端点、代次和序号。切换工程或开始新的导出尝试时，分配新的端点标识。跳转或替换计划时，先使未完成的工作失效，再发布新计划。拒绝过期回复和旧进程的退出通知。新进程不得复用仍在使用的映射。
3. 激活前为两个方向分别预分配有界的单生产者、单消费者环形队列。使用已确认能跨进程工作的原子操作，以 release 顺序发布写完的槽位，以 acquire 顺序读取。使用前核对代次、连续流帧区间、计数和偏移量是否符合本地限制。为短片段预留足够的描述符。循环跳转会改变工程时间，连续流的帧计数仍然递增。
4. 回调对每个片段只尝试提交一次，只读取当前到期的输出区间。限制每次回调的工作量。回调内不得等待、自旋、分配内存、执行控制通道 I/O 或回收映射。输入队列已满时，将相应区间标记为缺失。输出缺失或迟到时，效果器返回已对齐延迟的干声，乐器返回静音。丢弃过期结果，标记中断并统计未按时完成的次数。为音符释放预留容量。由控制线程重新同步，并在所有使用方脱离后回收旧映射。
5. 进程退出、控制数据异常、到达截止时间或授权撤销时，先让当前代次失效。解除编辑器绑定，停止受影响的进程并报告故障。重新核对请求，在新代次中恢复已确认的检查点后才能启用。避免重放未获确认的编辑。限制重试次数，恢复失败后保留已旁通的占位实例和手动重试入口。故障和重启不修改工程，也不增加撤销步骤。

## 对接实例身份、参数和编辑器

内置设备和第三方设备共用工程的身份模型。格式和处理器类 ID 标识类型。实例移动时保留 ID，复制时获得新 ID。链内索引、路径和工作进程代次都是临时信息。把不透明的组件与控制器快照存为独立的不可变资源，通过工程相对路径引用，避免占用[工程文本的 4 MiB 限额](../engine/src/format.rs)。撤销、模板、副本、缺失插件和排队中的导出都要保留所需引用。对于 VST3，先恢复组件状态，再通过 `setComponentState` 将其传给[控制器](https://steinbergmedia.github.io/vst3_doc/vstinterfaces/classSteinberg_1_1Vst_1_1IEditController.html)，最后恢复控制器自身已保存的状态（如有）。

将实例 ID 和原生 [ParamID](https://steinbergmedia.github.io/vst3_doc/vstinterfaces/structSteinberg_1_1Vst_1_1ParameterInfo.html) 映射到统一参数接口。保留 [0, 1] 范围内的归一化值、原生显示文本、单位、步数、只读和可自动化标志。原生编辑手势与内置控件都通过同一套检查修订号的[会话编辑操作](../engine/src/session.rs)提交，一次完成的手势对应一个撤销步骤。避免把回传的更新再次提交。通过[命令目录](../engine/src/api.rs)向面板、GUI、CLI、MCP 和脚本提供获准的操作。应用内置通用控件和恢复操作。

在工作进程的 UI 线程创建支持按显示器感知 DPI 的浮动窗口。检查 `kPlatformTypeHWND`，设置宿主框架，将 [IPlugView](https://steinbergmedia.github.io/vst3_doc/base/classSteinberg_1_1IPlugView.html) 挂接到本进程的 HWND。处理消息并转发焦点变化。遵守尺寸约束。如果 `resizeView` 改变了尺寸，在同一调用栈内调用 `onSize`。Windows 视图矩形使用物理像素。挂接时和独立窗口收到 [WM_DPICHANGED](https://learn.microsoft.com/en-us/windows/win32/hidpi/wm-dpichanged) 时，通过[内容缩放接口](https://steinbergmedia.github.io/vst3_doc/base/classSteinberg_1_1IPlugViewContentScaleSupport.html)提供 `DPI / 96` 的比例。内嵌视图按 `DPI / 96 × scale` 计算，其中 DPI 取自桌面。若协商期间同步调用了 `resizeView`，采用这次调整的尺寸。否则读取视图接受的尺寸。DPI 缩放只应用一次。关闭时调用 `removed`，解除框架绑定并释放视图。原生视图失败时保留通用控件。

## 对齐时间、路由和导出

[时间映射](../protocol/src/time_map.rs)跨拍号累计四分音符数。6/8 拍的一小节增加三个四分音符。[调度器](../engine/src/audio/graph/hosted.rs)在速度或拍号变化对应的取整帧、循环回绕处和输入边界切分片段。每个处理器收到的 [ProcessContext](https://steinbergmedia.github.io/vst3_doc/vstinterfaces/structSteinberg_1_1Vst_1_1ProcessContext.html) 对应其首个输入帧，已计入路由延迟和前序处理器的延迟。渐变速度取该帧的瞬时 BPM。音符位置按事件所在帧的积分时间映射计算。循环边界和小节起点均以四分音符为单位。

对运行中的实例，可按 `instance_id` 查询 `parameters`。例如原生参数行 `plugin:fx:vst3_42` 对应标准 ParamID，与离线适配器的字段键分开。用 `get_parameter` 读取启动时的归一化值，指定拍位置则读取曲线值。用 `edit_curves` 编辑曲线，沿用工程修订号和撤销顺序。脚本读取元数据需要 `plugins.read` 和 `project.read`，编辑则需要 `plugins.write` 和 `project.write`。曲线不能授予运行权限。找不到参数 ID 或参数不支持自动化时，计划会被拒绝。

[曲线预备](../engine/src/plugins/host/schedule.rs)在回调前解析共享轴和变换。边界、保持段和恢复启动值的时刻均按绝对帧取整。曲线段用分段线性插值近似。每份计划最多预备 500,000 个点，每个工作进程最多承载 32 个自动化参数。每个数据包可容纳 256 个变化点，超出时拆为更短的片段。同一偏移处优先使用预定值，覆盖编辑器手势。原生输入队列预先分配。控制器枚举每台设备最多 4,096 个参数，同时受握手消息 1 MiB 上限约束。

在各插件原生延迟之和的基础上，每个实时工作进程只增加一次 1,024 帧。现有路由上限仍然适用。实例的 `tail_frames` 表示原生尾音帧数，4294967295 表示无限。实时尾音在串联时累加，并联时取最长路径，最多保留 30 秒。插件报告布局或延迟变化时，工作进程失效，恢复时需重新启动。

[导出队列](../engine/src/exports.rs)按原始静音、独奏和路由设置分别检查混音与分轨。所需的已启用设备须固定指纹并完成查找。仅由辅助返回供给的分轨包含到该插入位为止的路径和相关侧链，不包括后续处理器及其独有的侧链。本机 GUI 或 CLI 直接传入 `request_plugin_hosts: true`，为每次导出尝试的每条插件链请求确认。每批最多固定 32 条插件链和 256 MiB 状态资源。每次重试需重新授权。实时授权、共享映射和编辑器手势均不参与导出。拒绝授权、资源缺失、媒体源未准备或处理器不受支持时会明确报错。

[离线工作进程](../engine/src/plugins/host/offline.rs)重新检查指纹并恢复冻结状态。它向 VST2 报告离线处理模式，对 VST3 使用 `kOffline`，对 CLAP 使用 `CLAP_RENDER_OFFLINE`。每个片段最多等待两秒以接收匹配的回复，支持取消。该路径不增加实时流水线延迟。写入器通过预滚和裁剪消除原生和路由延迟，再开始计算输出帧数。批次的 `tail_frames` 给全部输出统一追加零到 30 秒的尾音区间，包括没有报告尾音的分轨。零帧保留原请求时长。故障或过期回复会阻止发布。已有文件不会被覆盖。

## 构建与分发

固定 [SDK 3.8.1 build 84](https://github.com/steinbergmedia/vst3sdk/blob/v3.8.1_build_84/README.md) 和四个必需子模块的修订。构建可选桥接库时提供已验证的 SDK 根目录。使用 [CMake 3.25 或更高版本](https://github.com/steinbergmedia/vst3sdk/blob/v3.8.1_build_84/CMakeLists.txt)，将 `sdk_hosting` 链入桥接层，关闭示例和 VSTGUI，确保 MSVC x64、运行库及构建配置与 Rust 目标匹配。普通构建不依赖 SDK。将版本匹配的工作进程和协议一起打包。其他平台需要各自的模块加载器、窗口集成和验证。不提供 x86 桥接。

**此 VST2 宿主构建仅供本地使用，请勿分发其二进制文件。** 独立的 Rust 实现参考了公开的互操作资料，不包含 Steinberg VST2 SDK 文件或头文件。根据 [Steinberg 授权 FAQ](https://steinbergmedia.github.io/vst3_dev_portal/pages/FAQ/Licensing.html)，分发 VST2 宿主或插件二进制文件须持有 2018 年 10 月前签署的 VST2 协议。VST3 SDK 许可证不授予这项权利。

[VST3 SDK 使用 MIT 许可](https://github.com/steinbergmedia/vst3sdk/blob/v3.8.1_build_84/LICENSE.txt)。分发副本或实质性部分时保留版权和许可声明。商标规则须另行核对。[plughost 和辅助程序](https://github.com/emulette/plughost/blob/v0.7.0/README.md)要求版本一致，使用 Rust 1.92 或更高版本，可从 MIT 和 Apache-2.0 中选择一种许可。分发辅助程序时，附上适用的 SDK 头文件和依赖项声明。两条路线都不提供分发第三方插件的权利。

## 复现控制协议检查

在仓库根目录使用 Python 3.10 或更高版本运行。[验证工具](../tools/vst_contract.py)和[测试](../tools/vst_contract_tests.py)只使用标准库。

```powershell
python -B tools/vst_contract.py
python -B -m unittest discover -s tools -p vst_contract_tests.py -v
```

验证工具先后启动两个 Python 进程，各用独立的私有管道。28 字节的回显消息包含 `VCT1` 和三个小端无符号 64 位字段，分别表示端点标识、代次和序号。序号零用于确认启动。首个进程故意不回答下一条请求。到达 50 毫秒的截止时间后，控制端使该代次失效。重启一次后，即使序号重复，重放旧消息也必须失败。只有当前进程的回显能完成请求。检查失败时以非零状态退出。

测试注入时间和授权决定，检查恰好到达截止时间、管道断开、旧进程退出、重复消息、异常帧、撤销授权和只允许重启一次的限制。这些是验证工具的设置。检查结果不能证明插件兼容性或实时性能。真实状态往返、处理期间的共享内存顺序与时序、跨显示器编辑器行为、实际延迟、音频和导出仍待验证。

## Windows 检查范围

Windows x64 构建包含引擎、桌面、本地传输、协议及[嵌套基准示例](../engine/examples/benchmark.rs)。示例仅编译。隔离测试通过了 48 条合成状态引擎检查、4 条本地邮箱检查、2 条追踪协议检查和 26 条桌面检查。范围包括[工作进程领取](postmortem/f8ca4df1-5e41-4e98-b1e3-a37905559b10-worker-checkout.zh.md)、[ARA 迟到取消](postmortem/9fed7934-9834-475b-b854-aba404a546fc-ara-trust-cancellation.zh.md)及[桌面访问信任名单](postmortem/4339c307-08ea-4a58-b750-e8dd5bd27450-desktop-plugin-confirmations.zh.md)。

检查使用临时设置与模拟决定。原生弹窗、真实账户存储、第三方代码、设备输入输出、实时播放、导出和进程启动性能仍未验证。
