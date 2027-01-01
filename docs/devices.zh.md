# 音频设备与输入监听

[English](devices.md) | 中文

[文档首页](README.zh.md) · [用户手册](guide.zh.md) · [脚本与自动化](automation.zh.md)

## 选择设备和通道

1. 打开**设置 → 音频设备**。点击**刷新设备**会扫描 CPAL 默认音频系统。在 Windows 上，支持 ASIO 的引擎还可能在扫描期间加载原生驱动。将鼠标悬停在列表中的设备上，可以通过 ID 区分同名设备。展开**支持的格式**，查看通道数、采样率和缓冲范围。
2. 输出可以保留**系统默认**，也可以指定设备。输入初始为关闭状态。选择输入只会保存偏好，不会打开麦克风。
3. 为输入和输出分别选择**自动**、**单声道**或**立体声**。通道从 1 开始编号。立体声按左、右顺序使用两个不同通道。自动输出优先使用通道 1 和 2，只有一个通道时使用通道 1。自动输入使用通道 1。单声道输入同时送往音轨左右两侧。单声道输出取立体声混音的左右平均值。其余输出通道保持静音。
4. 不勾选**采样率**和**缓冲大小**时使用驱动默认值，也可以分别输入 Hz 和帧数。这两项同时用于输入和输出。点击**应用设备设置**。配置发生变化时，引擎会停止播放、释放活动的流并解除输入准备。点击**还原**可以放弃草稿。即使设备已断开，也能先点击**设备默认值**，再点击**应用设备设置**清除选择。

播放、现场演奏或监听时，引擎按需打开输出。指定设备丢失时，引擎不会自动换用其他设备。请刷新列表并重新选择。从选择设备到打开流之间，驱动支持的格式可能发生变化。

## 在 Windows 上使用 ASIO

默认音频系统仍为 WASAPI。要使用 ASIO，请选用启用了 `asio` 特性的引擎，并使用由该引擎启动并验证的桌面。即便尚未选择设备，点击**刷新设备**也可能将已安装的 ASIO 驱动加载到引擎中。

1. 选择**前台**模式。先结束录制，保存待处理的录音，再解除输入准备。停止播放，松开按住的琴键，等待输出关闭。确认 `status.devices.input` 和 `status.devices.output` 均为 `null`。
2. 点击**刷新设备**。仅当前台或实时模式下的桌面直接发出请求、输入和输出流均已关闭且本会话能独占 Velto 的实时设备使用权时，引擎才会扫描 ASIO。受管会话中的桌面还需具备全局设备权限。休眠会话返回 `busy`。
3. 手动选择 ASIO 设备。使用列表中的完整 ID。若输入和输出均使用 ASIO，请选择同一驱动。若无默认采样率，请选择支持的采样率，单位为 Hz。应用设置。
4. 每次重启引擎后，在播放或准备输入之前再次刷新。引擎会保留已保存的 ID，启动时 ASIO 列表为空。若找不到设备，请先检查警告和驱动，再重试。

若输出仍未关闭，请检查是否处于**实时**模式或仍连接着 [MIDI 端口](midi-ports.zh.md)。断开 MIDI 输入会关闭自动重连，断开 MIDI 输出会将其移出现场路由。

如果另一会话占用了设备、本会话在后台或仍有流打开，请求成功时返回缓存的 ASIO 条目。在直连会话中，获准的 CLI、MCP 和脚本请求也使用这份缓存。缓存可能为空或已经过时。

### 构建可选后端

在 Windows x64 上用 MSVC 构建时，请参阅 [CPAL 配置说明](https://docs.rs/crate/cpal/0.18.2/source/README.md)。在仓库根目录新开 PowerShell 会话，按实际安装位置调整以下路径。`CPAL_ASIO_DIR` 应指向包含 `common` 和 `host/pc` 的 SDK 根目录。未显式指定路径时，即使 Cargo 处于离线模式，`asio-sys` 0.4.0 的构建脚本也可能尝试下载 SDK。

使用 ASIO SDK 2.3.5 时，请将根目录同时加入 MSVC 和 bindgen 的头文件搜索路径。以下参数中的 SDK 路径请用正斜杠，避免空格。

```powershell
$env:CPAL_ASIO_DIR = 'D:/SDK/ASIOSDK'
$env:LIBCLANG_PATH = 'C:/Program Files/LLVM/bin'
$env:CXXFLAGS = "/I$env:CPAL_ASIO_DIR"
$env:BINDGEN_EXTRA_CLANG_ARGS = "-I$env:CPAL_ASIO_DIR"
cargo build --locked -p velto-engine -p velto-ui --bins --features velto-engine/asio
```

启动[直连会话](guide.zh.md)时，请使用此构建目录中的引擎和 GUI。按指南中的示例创建临时工程，跳过默认的工作区构建步骤。给引擎命令加上 `--desktop`，跳过单独启动 GUI 的命令。标准启动脚本会按默认特性构建。

## 为一条音轨准备输入并监听

经验证的桌面端可以自动连接 [MIDI 键盘](midi-ports.zh.md)。演奏时可能会打开音频输出。连接或恢复 MIDI 输入不会让麦克风进入录音准备状态，也不会开始录制。

在由引擎启动并验证的桌面端，你可以直接使用界面控件准备输入、监听和录音，无需添加启动参数。在受管会话中，桌面端需要整个工程的 `devices` 权限才能准备输入和监听。开始或保存录音还需要整个工程的 `files` 和 `edit` 权限。启动 Velto、打开工程或恢复布局都不会打开麦克风。脚本、动作调用和其他客户端（包括远程客户端）不会继承桌面端的权限。下文的共享参数只适用于直连会话。仅有轨道写权限不能操作设备。

1. 应用输入设备选择，指定**输入音轨**，然后点击**准备输入**。操作系统也可能要求授权。准备时只会打开一路输入流，不会录音或写入媒体文件。
2. 请使用耳机以免产生啸叫。勾选**通过音轨监听**后，输入信号会经过该轨的增益、声像、静音、独奏、总线和主输出。停止播放时也能监听。监听要求输入与输出采样率相同。如果默认值不同，请选两者都支持的采样率。不同设备的独立时钟可能会漂移。
3. 取消勾选监听后，输入仍处于准备状态，但听不到输入信号。点击设置页或状态栏的**解除准备**可关闭输入。更换目标音轨前，请先解除准备。

改变当前选中的音轨不会改变已准备的输入目标。输入准备状态仅对当前会话有效。移除目标音轨、更改设备偏好或流断开都会解除准备。直接发出准备命令的桌面窗口断开连接时，也会解除准备。仅授权监听时，单次调用的客户端和脚本可在请求结束后让共享输入继续保持准备状态。停止播放会保留输入准备状态。

## 录音与指定范围切入

1. 在**设置 → 音频设备**中手动准备输入，关闭设置。定位播放头，在状态栏打开**录制音频**。
2. 设置**预备拍数**，选择**从播放头位置开始录音**。若只想录制指定范围，请先在**检查器 → 循环范围**中设置范围，将播放头移到起点或之前，然后选择**在循环范围内切入录音**。无需开启循环播放。切入前的帧会被丢弃。到达切出点或工程末尾后，本次录音会等待你决定是否保存。
3. 选择**停止并保存**保留已收到的有效帧，或选择**取消**放弃录音。两者都会让输入保持准备状态。选择**解除准备并丢弃录音**还会关闭输入。保存时，Velto 会自动[准备录音素材](guide.zh.md)，生成立体声 32 位浮点 WAV 文件，添加一条媒体引用，并在已准备的音轨上放置片段。原有重叠片段不变。一次撤销可移除引用和片段，文件仍然保留。在受管会话中，录音暂存于工作区，直到你保存 `.veltopack` 工程包。在直连会话中，保存录音会一并保存工程包内所有待写入的修改。若完成录音后发布失败，请先保留错误提示中列出的恢复 WAV，再从授权目录导入。包内录音无需通过 `--media-dir` 授权目录，包外素材仍需单独授权。

## 授权其他客户端

音频权限与 [MIDI 端口共享](midi-ports.zh.md)相互独立。下列两个音频参数都不会共享 MIDI 端口。通过 `-MidiPorts` 或 `--allow-midi ID` 共享端口不会授予麦克风访问权，也不允许其他客户端修改桌面端保存的 MIDI 输入偏好。

仅在信任连接此引擎的**所有客户端**时，才给[启动脚本](../tools/Start-Velto.ps1)或引擎添加以下可选参数。授权对当前引擎有效，直到引擎退出。两个参数都不会打开输入或开始录音。

| 启动脚本 | 引擎 | 其他客户端可请求的操作 |
| --- | --- | --- |
| `-AllowAudioInput` | `--allow-audio-input` | 准备和监听输入，不能录音。 |
| `-AllowAudioRecording` | `--allow-audio-recording` | 准备输入、监听和录音。 |

请在发出请求的连接上查看 `status.devices.input_allowed` 和 `recording_allowed`。客户端标签、工程、布局和偏好文件都无法授予权限。脚本还需要下文列出的权限。 `monitoring_shared` 为真时，拥有输入权限的客户端可以切换同一条已准备音轨的监听状态。录音归属不会随之转移。

### 通过 API 录音

发送以下请求前，请先为客户端授予录音权限。准备输入和控制录音必须共用同一条长连接。桌面端、MCP 桥接器和 `velto-cli session` 各自保持一条连接。请用已配置的输入和音轨、从 `get` 读取的 `document.project.id` 和版本号替换示例值，再使用开始录音时返回的 `take_id`。如要放弃录音，请改发 `cancel`，仅附带录音 ID。

```json
{"op":"set_audio_input","armed":true,"input":"IN_ID","track":"keys"}
{"op":"audio_recording","action":"start","project_id":"p_example","revision":42,"input":"IN_ID","track":"keys","beat":2,"count_in_beats":4,"punch":{"start":4,"end":8}}
{"op":"audio_recording","action":"status"}
{"op":"audio_recording","action":"stop","revision":42,"take_id":"take_example"}
```

- **预备拍。** 开始时可用 `count_in_beats` 指定 0 至 32 个整拍，默认 0。引擎按 `beat` 之前各拍的时长丢弃输入，状态栏显示剩余拍数 `count_in_remaining`。早于工程第 0 拍的部分沿用初始速度和拍号。倒数只作视觉提示，不启动播放。可随时取消，不产生撤销记录。
- **时钟。** 倒数结束后的首个输入帧对应 `beat`。引擎使用工程时间映射和输入采样率，将绝对位置四舍五入到帧，只保留从切入点到切出点之前的帧。省略 `punch` 时，范围从 `beat` 延伸到工程末尾。范围至少应包含一帧，并符合传统 WAV 小于 4 GiB 的限制。录音按输入时钟推进，播放、跳转和循环均不影响录音位置。目前不补偿输出延迟和时钟漂移。
- **控制权。** 查看 `status.devices.recording_allowed`、`owns_input`、`recording` 和 `recording_error`。任意客户端都能查看进度。私有输入仅可由通过身份校验的桌面解除准备。共享输入权限后，其他客户端也可以出于安全需要解除准备。一次只能录制一条，仅直接准备输入的连接可开始、保存或取消录音。该连接断开时会释放输入并丢弃录音。`status` 动作返回的 `take` 包含当前拍位置、已保留的帧数、采样率、范围、`waiting` 和 `ready`，空闲时为 null。
- **故障处理。** 输入丢失、流停滞、丢帧、驱动缓冲溢出、写入错误或工程发生变化都会使本次录音失效。无法保存空录音。停止并保存时必须使用开始时的版本号。错误的 ID 或版本号无法结束另一条录音。文件发布前发生冲突不会新建媒体文件。如果保存失败且错误信息中给出了可恢复的 WAV 路径，请在**浏览器 → 媒体素材**中按该路径查找文件。已有文件不会被覆盖。

## 使用公共操作

[CLI 和 MCP](guide.zh.md) 使用同一套操作。列出设备无需输入权限。桌面已准备私有输入时，其他客户端不能解除准备，也不能通过更改配置关闭输入流。要用第三和第四条请求准备输入并开启监听，启动时需添加上面任一音频参数。逐条发送以下请求，把设备占位符替换为首个响应中的 ID，并使用有效的音轨 ID。

```json
{"op":"list_audio_devices"}
{"op":"configure_audio","settings":{"output":"OUT_ID","output_channels":[3,4],"input":"IN_ID","input_channels":[5],"sample_rate":48000,"buffer_frames":256}}
{"op":"set_audio_input","armed":true,"input":"IN_ID","track":"keys","monitor":false}
{"op":"set_audio_input","armed":true,"input":"IN_ID","track":"keys","monitor":true}
{"op":"set_audio_input","armed":false}
```

- `list_audio_devices` 返回 `outputs`、`inputs` 和 `warnings`。每个设备端点都有不透明的 `id`、`name`、`is_default`、`default_rate` 和 `formats`。每种格式列出通道数、采样格式、包含两端的采样率范围以及以帧为单位的缓冲范围。缓冲范围为空时，由驱动最终决定。
- `configure_audio` 替换整个 `settings.audio` 对象，省略的字段恢复默认值。引擎会按可用格式一并核对通道路由、采样率和缓冲大小。采样率范围为 1 至 768,000 Hz，缓冲大小范围为 1 至 65,536 帧。编辑前先用 `get_settings` 读取现有值。引擎会检查设置文件是否有并发写入冲突。发生错误时保留当前配置。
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

通过 `get`、`sync` 或 `status` 查看 `status.devices`。其中包含偏好、`input_allowed`、`armed_track`、`monitoring` 以及活动的 `input` 和 `output` 详情。每条流的 `requested_frames` 是请求的缓冲帧数，`callback_frames` 是最近一次回调的帧数，可能变化。Windows 还为每条流报告两个值。`buffer_frames` 是打开流时报告的缓冲帧数。`timestamp_latency_ns` 表示输入从采集到回调、输出从回调到播放的时间戳差值，单位为纳秒，只报告正值。两个方向各自估算，往返延迟需要另行实测。无法取得的值为 `null`。`xruns` 统计驱动缓冲欠载或溢出的次数。`monitor_drops` 统计队列填满时丢弃的帧数，`monitor_misses` 统计队列为空时缺少的帧数。如果这些计数持续上升，可尝试增大缓冲。

输入故障查看 `status.devices.input_error`，输出故障查看 `status.audio_error`，设置重载问题查看 `settings_error`。调用被拒绝时还会返回 `denied`、`invalid`、`busy`、`settings` 或 `audio` 等错误码。恢复设备或修正设置后，请手动重试。
