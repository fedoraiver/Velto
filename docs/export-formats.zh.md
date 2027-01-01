# 音频导出格式

[English](export-formats.md) | 中文

打开**文件**菜单，选择**导出音频**。选择**完整混音**或**轨道与总线**。为整批文件选择一种格式，设置采样率、拍数范围和未占用的文件名。若选择 WAV、AIFF 或 FLAC，还要指定位深。点击**加入队列**，然后在[导出队列](guide.zh.md)中查看进度。

## 选择格式

| 格式 | `format` | `bit_depth` | 文件扩展名 | 限制或编码设置 |
| --- | --- | --- | --- | --- |
| [WAV](https://www.mmsp.ece.mcgill.ca/Documents/AudioFormats/WAVE/WAVE.html) | `wav` | `16` 或 `24` 表示有符号 PCM，`32` 表示 IEEE 浮点 | `.wav` | 4 GiB |
| [AIFF](https://www.mmsp.ece.mcgill.ca/Documents/AudioFormats/AIFF/Docs/AIFF-1.3.pdf) | `aiff` | `16` 或 `24` 表示有符号 PCM | `.aiff` 或 `.aif` | 2 GiB |
| FLAC | `flac` | `16` 或 `24` 表示有符号 PCM | `.flac` | 少于 2³⁶ 个立体声帧 |
| MP3 | `mp3` | 省略或填 `16` | `.mp3` | 192 kb/s，含 Info 标签小于 4 GiB |
| Ogg Vorbis | `ogg_vorbis` | 省略或填 `16` | `.ogg` | 可变码率，质量设为 0.6 |
| ADTS 封装的 AAC-LC | `aac` | 省略或填 `16` | `.aac` | 目标码率 192 kb/s |

所有输出都是立体声。离线导出默认为 48000 Hz、16 位 WAV。MP3 可选 44100 或 48000 Hz，其余格式还支持 96000 Hz。从 96000 Hz 切换到 MP3 时，界面会选中 48000 Hz，并将尾音限制在新采样率下的 30 秒以内。[实时导出](realtime-export.zh.md)的采样率必须与当前输出一致。

要无损压缩整数 PCM，可选 FLAC。要保留浮点采样值，可选 32 位浮点 WAV。选择 MP3、Ogg Vorbis 或 AAC 时，对话框会隐藏位深选项。API 中的 `16` 仅作占位。编码器接收经过可选[响度调整](export-loudness.zh.md)的浮点采样，解码后的峰值可能改变。要求分轨精确到采样点对齐时，优先选 WAV、AIFF 或 FLAC。播放器可能保留有损文件的起始预填帧或末尾填充帧。

对话框会补上缺失的扩展名，并在切换格式时更新与原格式匹配的扩展名，保留文件名主体。从 32 位 WAV 切换到 AIFF 或 FLAC 时，界面会选中 24 位 PCM。扩展名与格式冲突时无法提交。AAC 文件采用 ADTS 封装，要求使用 `.aac`，队列会拒绝 `.m4a`。

## 从客户端提交一批任务

未指定工程时，启动器默认通过 Manager 打开 `%LOCALAPPDATA%\Velto\Projects\Sketch.veltopack`。仅当该文件不存在时，启动器才会将[出厂的 Sketch 工程包](../assets/templates/Sketch.veltopack)复制到这里。先用 `get` 读取当前版本。下面的示例将 Sketch 的完整混音和一条对齐的分轨加入队列，格式为 AIFF。两个输出路径均为相对路径，文件会保存在工程包所在的目录中。请把 `17` 换成当前版本。CLI 和 MCP 调用 `queue_exports` 时传入相同的参数，省略 `op` 字段。

```json
{
  "op": "queue_exports",
  "revision": 17,
  "format": "aiff",
  "bit_depth": 24,
  "sample_rate": 48000,
  "start": 0,
  "end": 16,
  "outputs": [
    {"path": "mix.aiff"},
    {"source": "keys", "path": "keys.aiff"}
  ]
}
```

用 `describe` 查看支持的取值。API 会检查每条路径的扩展名是否与格式匹配，检查时不区分大小写。只要有一个扩展名冲突、位深不受支持或导出范围超出容量上限，引擎就会拒绝整批任务。要导出另一种格式，请使用新路径另行提交一批任务。快捷命令 `export_wav` 始终按默认设置导出整曲混音。

拥有 `actions.invoke` 和 `exports.write` 权限的[受信任脚本](automation.zh.md)可以使用调用时的工程版本提交一批任务。导出和工程编辑应分开执行。

```python
def run(ctx):
    ctx.actions.invoke("velto.queue_exports", format="wav", bit_depth=32,
                       outputs=[{"path": "mix-float.wav"}])
```

用返回的任务 ID 匹配 `status.exports[].id`。每个任务及其[导出事件](events.zh.md)都会报告 `format` 和 `bit_depth`。只有 `completed` 表示最终文件已生成。在生成最终文件前可以取消任务。重试失败或已取消的任务时，即使更换路径，也会保留原格式、位深、区间和工程快照。已有文件不会被覆盖。导出不改变工程历史，也无法撤销。
