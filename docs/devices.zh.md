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

改变当前选中的音轨不会改变已准备的输入目标。移除目标音轨、切换工程、更改设备偏好或流断开都会解除准备。直接发出准备命令的桌面窗口断开连接时，也会解除准备。单次调用的客户端和脚本发出的命令会持续影响共享会话，直到解除准备。停止播放会保留输入准备状态。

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

更改或撤销受信清单时，引擎会解除由脚本准备或控制过的输入。

| 动作 | 附加权限 |
| --- | --- |
| `velto.list_audio_devices` | `devices.read` |
| `velto.configure_audio` | `devices.write` |
| `velto.set_audio_input` | `audio.input`，准备输入时还需要引擎启动参数 |

通过 `get`、`sync` 或 `status` 查看 `status.devices`。其中包含偏好、`input_allowed`、`armed_track`、`monitoring` 以及活动的 `input` 和 `output` 详情。可对照请求的 `requested_frames` 和最近一次观察到的 `callback_frames`，后者可能变化。`xruns` 统计驱动缓冲欠载或溢出的次数。`monitor_drops` 统计队列填满时丢弃的帧数，`monitor_misses` 统计队列为空时缺少的帧数。如果这些计数持续上升，可尝试增大缓冲。

输入故障查看 `status.devices.input_error`，输出故障查看 `status.audio_error`，设置重载问题查看 `settings_error`。调用被拒绝时还会返回 `denied`、`invalid`、`busy`、`settings` 或 `audio` 等错误码。恢复设备或修正设置后，请手动重试。
