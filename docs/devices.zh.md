# 音频设备与输入监听

[English](devices.md) | 中文

[文档首页](README.zh.md) · [用户手册](guide.zh.md) · [脚本与自动化](automation.zh.md)

## 选择设备和通道

1. 打开**设置 → 音频设备 → 刷新设备**。引擎会按请求扫描 CPAL 默认音频系统。将鼠标悬停在列表中的设备上，可以通过 ID 区分同名设备。展开**支持的格式**，查看通道数、采样率和缓冲范围。
2. 输出可以保留**系统默认**，也可以指定设备。输入初始为关闭状态。选择输入只会保存偏好，不会打开麦克风。
3. 为输入和输出分别选择**自动**、**单声道**或**立体声**。通道从 1 开始编号。立体声按左、右顺序使用两个不同通道。自动输出优先使用通道 1 和 2，只有一个通道时使用通道 1。自动输入使用通道 1。单声道输入同时送往音轨左右两侧。单声道输出取立体声混音的左右平均值。其余输出通道保持静音。
4. 不勾选**采样率**和**缓冲大小**时使用驱动默认值，也可以分别输入 Hz 和帧数。这两项同时用于输入和输出。点击**应用设备设置**。配置发生变化时，引擎会停止播放、释放活动的流并解除输入准备。点击**还原**可以放弃草稿。即使设备已断开，也能先点击**设备默认值**，再点击**应用设备设置**清除选择。

播放、现场演奏或监听时，引擎按需打开输出。指定设备丢失时，引擎不会自动换用其他设备。请刷新列表并重新选择。从选择设备到打开流之间，驱动支持的格式可能发生变化。

## 为一条音轨准备输入并监听

输入默认锁定。要允许本次会话准备输入，请给 [Start-Velto.ps1](../tools/Start-Velto.ps1) 加上 `-AllowAudioInput`，或给引擎加上 `--allow-audio-input`。该参数允许**任意本机 API 客户端**请求打开输入。请只在可信会话中启用。引擎不会对客户端标签进行身份验证。工程、布局和偏好文件都无法授予这项权限。

1. 应用输入设备选择，指定**输入音轨**，然后点击**准备输入**。操作系统也可能要求授权。准备时只会打开一路输入流，不会录音或写入媒体文件。
2. 请使用耳机以免产生啸叫。勾选**通过音轨监听**后，输入信号会经过该轨的增益、声像、静音、独奏、总线和主输出。停止播放时也能监听。监听要求输入与输出采样率相同。如果默认值不同，请选两者都支持的采样率。不同设备的独立时钟可能会漂移。
3. 取消勾选监听后，输入仍处于准备状态，但听不到输入信号。点击设置页或状态栏的**解除准备**可关闭输入。更换目标音轨前，请先解除准备。

改变当前选中的音轨不会改变已准备的输入目标。移除目标音轨、切换工程、更改设备偏好或流断开都会解除准备。直接发出准备命令的桌面窗口断开连接时，也会解除准备。仅授权监听时，单次调用的客户端和脚本可在请求结束后让共享输入继续保持准备状态。停止播放会保留输入准备状态。

## 录音与指定范围切入

1. 给启动脚本加上 `-AllowAudioRecording`，或给引擎加上 `--allow-audio-recording`。本次运行期间，任意本机客户端都可准备和监听输入，并主动请求录音。请仅在客户端可信时使用。选择设备、准备输入、打开工程或恢复布局都不会开始录音。
2. 在**设置 → 音频设备**中手动准备输入，关闭设置。定位播放头，在状态栏打开**录制音频**，设置**预备拍数**，选择**从播放头位置开始录音**。若只想录制指定范围，请先在**检查器 → 循环范围**中设置范围，将播放头移到起点或之前，然后选择**在循环范围内切入录音**。无需开启循环播放。切入前的帧会被丢弃。到达切出点或工程末尾后，本次录音会等待你决定是否保存。
3. 选择**停止并保存**保留已收到的有效帧，或选择**取消**放弃录音。两者都会让输入保持准备状态。选择**解除准备并丢弃录音**还会关闭输入。保存时会在工程旁新建一个立体声 32 位浮点 WAV 文件，添加一条媒体引用，并在已准备的音轨上放置片段。原有重叠片段不变。一次撤销可移除引用和片段，文件仍然保留。要播放或导出这段录音，请从启动时授权的目录[加载已保存的素材](guide.zh.md)。保存录音不会授予读取权限。

准备输入和控制录音必须共用同一条长连接。桌面端、MCP 桥接器和 `velto session` 各自保持一条连接。请用已配置的输入和音轨、从 `get` 读取的 `document.project.id` 和版本号替换示例值，再使用开始录音时返回的 `take_id`。如要放弃录音，请改发 `cancel`，仅附带录音 ID。

```json
{"op":"set_audio_input","armed":true,"input":"IN_ID","track":"keys"}
{"op":"audio_recording","action":"start","project_id":"p_example","revision":42,"input":"IN_ID","track":"keys","beat":2,"count_in_beats":4,"punch":{"start":4,"end":8}}
{"op":"audio_recording","action":"status"}
{"op":"audio_recording","action":"stop","revision":42,"take_id":"take_example"}
```

- **预备拍。** 开始时可用 `count_in_beats` 指定 0 至 32 个整拍，默认 0。引擎按 `beat` 之前各拍的时长丢弃输入，状态栏显示剩余拍数 `count_in_remaining`。早于工程第 0 拍的部分沿用初始速度和拍号。倒数只作视觉提示，不启动播放。可随时取消，不产生撤销记录。
- **时钟。** 倒数结束后的首个输入帧对应 `beat`。引擎使用工程时间映射和输入采样率，将绝对位置四舍五入到帧，只保留从切入点到切出点之前的帧。省略 `punch` 时，范围从 `beat` 延伸到工程末尾。范围至少应包含一帧，并符合传统 WAV 小于 4 GiB 的限制。录音按输入时钟推进，播放、跳转和循环均不影响录音位置。目前不补偿输出延迟和时钟漂移。
- **控制权。** 查看 `status.devices.recording_allowed`、`owns_input`、`recording` 和 `recording_error`。任意客户端都能查看进度，必要时也可解除准备。一次只能录制一条，仅直接准备输入的连接可开始、保存或取消录音。该连接断开时会释放输入并丢弃录音。`status` 动作返回的 `take` 包含当前拍位置、已保留的帧数、采样率、范围、`waiting` 和 `ready`，空闲时为 null。
- **故障处理。** 输入丢失、流停滞、丢帧、驱动缓冲溢出、写入错误或工程发生变化都会使本次录音失效。无法保存空录音。停止并保存时必须使用开始时的版本号。错误的 ID 或版本号无法结束另一条录音。文件发布前发生冲突不会新建媒体文件。如果文件发布后工程保存失败，可用错误信息中的路径在**浏览器 → 媒体素材**中找回文件。已有文件不会被覆盖。

## 使用公共操作

[CLI 和 MCP](guide.zh.md) 使用同一套操作。逐条发送以下请求，把设备占位符替换为首个响应中的 ID，并使用有效的音轨 ID。第四条请求会开启监听。

```json
{"op":"list_audio_devices"}
{"op":"configure_audio","settings":{"output":"OUT_ID","output_channels":[3,4],"input":"IN_ID","input_channels":[5],"sample_rate":48000,"buffer_frames":256}}
{"op":"set_audio_input","armed":true,"input":"IN_ID","track":"keys","monitor":false}
{"op":"set_audio_input","armed":true,"input":"IN_ID","track":"keys","monitor":true}
{"op":"set_audio_input","armed":false}
```

- `list_audio_devices` 返回 `outputs`、`inputs` 和 `warnings`。每个设备端点都有不透明的 `id`、`name`、`is_default`、`default_rate` 和 `formats`。每种格式列出通道数、采样格式、包含两端的采样率范围以及以帧为单位的缓冲范围。缓冲范围为空时，由驱动最终决定。
- `configure_audio` 替换整个 `settings.audio` 对象，省略的字段恢复默认值。引擎会按可用格式一并核对通道路由、采样率和缓冲大小。范围分别为 1–768000 Hz 和 1–65536 帧。编辑前先用 `get_settings` 读取现有值。引擎会检查设置文件是否有并发写入冲突。发生错误时保留当前配置。
- `set_audio_input` 在准备输入时要求提供已选择的输入 ID 和音轨 ID。省略 `monitor` 会保持当前监听状态，初始为关闭。响应包含 `armed_track` 和 `monitoring`。这些操作都不会改变工程版本或撤销历史。

### 脚本与诊断

[受信脚本](packages.zh.md) 通过 `ctx.actions.invoke` 调用对应的 `velto.` 动作 ID。每次调用都需要 `actions.invoke` 和下表列出的权限。每个任务只运行一个设备动作，与编辑和预览分开。任务完成后，在其 `devices` 字段读取响应。访问 `ctx.transport.devices` 同时需要 `transport.read` 和 `devices.read`。

更改或撤销受信清单时，引擎会解除由脚本准备或控制过的输入。录音动作要求调用方在任务开始前通过同一连接直接准备输入。仅由脚本准备输入无法取得录音控制权。录音动作的结果保存在任务的 `recording` 字段中。

| 动作 | 附加权限 |
| --- | --- |
| `velto.list_audio_devices` | `devices.read` |
| `velto.configure_audio` | `devices.write` |
| `velto.set_audio_input` | `audio.input`，准备输入时还需要引擎启动参数 |
| `velto.audio_recording` | `audio.record`、`audio.input`、`devices.read`、`project.write`、`files.write` 和录音启动参数 |

通过 `get`、`sync` 或 `status` 查看 `status.devices`。其中包含偏好、`input_allowed`、`armed_track`、`monitoring` 以及活动的 `input` 和 `output` 详情。可对照请求的 `requested_frames` 和最近一次观察到的 `callback_frames`，后者可能变化。`xruns` 统计驱动缓冲欠载或溢出的次数。`monitor_drops` 统计队列填满时丢弃的帧数，`monitor_misses` 统计队列为空时缺少的帧数。如果这些计数持续上升，可尝试增大缓冲。

输入故障查看 `status.devices.input_error`，输出故障查看 `status.audio_error`，设置重载问题查看 `settings_error`。调用被拒绝时还会返回 `denied`、`invalid`、`busy`、`settings` 或 `audio` 等错误码。恢复设备或修正设置后，请手动重试。
