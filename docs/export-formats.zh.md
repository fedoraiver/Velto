# 音频导出格式

[English](export-formats.md) | 中文

打开**文件 → 导出音频**，选择**完整混音**或**轨道与总线**。为整批文件统一设置格式和位深。选好采样率、拍数范围和未占用的文件名，再点击**加入队列**。对于所有格式，[导出队列](guide.zh.md)都沿用相同的时间映射和信号路径。

## 选择格式

| 格式 | `format` | `bit_depth` | 文件扩展名 | 数据块上限 |
| --- | --- | --- | --- | --- |
| [WAV](https://www.mmsp.ece.mcgill.ca/Documents/AudioFormats/WAVE/WAVE.html) | `wav` | `16` 或 `24` 表示有符号 PCM，`32` 表示 IEEE 浮点 | `.wav` | 4 GiB |
| [AIFF](https://www.mmsp.ece.mcgill.ca/Documents/AudioFormats/AIFF/Docs/AIFF-1.3.pdf) | `aiff` | `16` 或 `24` 表示有符号 PCM | `.aiff` 或 `.aif` | 2 GiB |

所有文件均为未压缩的立体声，采样率可选 44100、48000 或 96000 Hz。默认导出 48000 Hz、16 位的 WAV 文件。需要更高精度时可选 24 位 PCM，要保留混音器输出的浮点采样值可选 32 位浮点 WAV。所有位深都沿用相同的主输出限幅。位深或采样率越高，单个文件可容纳的时长越短。

在对话框中省略扩展名时，界面会自动补全。切换格式时，与原格式匹配的扩展名会随之更新，文件名主体保持不变。从 32 位 WAV 切换到 AIFF 时，界面会选中 24 位 PCM。扩展名与格式冲突时无法提交。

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

用 `describe` 查看支持的取值。API 路径必须包含与格式匹配的扩展名，大小写均可。只要有一个扩展名冲突、位深不受支持或导出范围超出容量上限，引擎就会拒绝整批任务。要导出另一种格式，请使用新路径另行提交一批任务。快捷命令 `export_wav` 始终按默认设置导出整曲混音。

拥有 `actions.invoke` 和 `exports.write` 权限的[受信任脚本](automation.zh.md)可以使用调用时的工程版本提交一批任务。导出和工程编辑应分开执行。

```python
def run(ctx):
    ctx.actions.invoke("velto.queue_exports", format="wav", bit_depth=32,
                       outputs=[{"path": "mix-float.wav"}])
```

用返回的任务 ID 匹配 `status.exports[].id`。每个任务及其[导出事件](events.zh.md)都会报告 `format` 和 `bit_depth`。只有 `completed` 表示最终文件已生成。在生成最终文件前可以取消任务。重试失败或已取消的任务时，即使更换路径，也会保留原格式、位深、区间和工程快照。已有文件不会被覆盖。导出不改变工程历史，也无法撤销。
