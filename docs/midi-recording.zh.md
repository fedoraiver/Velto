# 录制内部 MIDI 音符

[English](midi-recording.md) | 中文

## 从桌面录制

1. 选择一个片段，打开状态栏的**录制 MIDI**，核对轨道、片段和从零开始的起始拍。播放头在所选片段内时，从播放头位置开始录制。否则从片段起点开始。录制独立计时，不跟随播放或循环。
2. 如需多轨录制，在其他轨道上分别选择包含该拍位的片段。使用能把音符发送到这些轨道的[键盘层](guide.zh.md)。选择待录轨道只过滤输入消息的目标，不改变键盘路由。
3. 选择**开始录制，保留原音符**或**开始录制，替换重叠的同音高音符**。看到录制指示后开始演奏。引擎记录单音、和弦及其力度，忽略控制消息、定时音符和开始录制前已按下的键。延音踏板只影响监听。
4. **停止并保存**会结束仍按住的音符，把所有待录轨道的改动作为一个事务保存。**取消**会丢弃本次录制。平时即兴演奏、空录制和取消都不会改变文件、修订号或撤销历史。

窗口失焦时会发送该窗口的紧急释放消息，结束该窗口仍按住的音符。同一连接上其他窗口的触发器彼此独立。连接断开会丢弃尚未提交的录制。工程变更会使本次录制失效，此时请读取最新快照后重新开始。

## 使用持久连接

用 `describe` 查找 `midi_recording`，或用 `describe_action` 查找 `midi.recording`。录制操作和[实时 MIDI 消息](guide.zh.md)需使用同一条 WebSocket 连接。MCP 桥接器会在整个标准输入输出会话期间保留这条连接。每条连接同时只能录制一次，每个引擎会话最多同时录制八次。

| 操作 | 字段和结果 |
| --- | --- |
| `start` | 传入从 `get_context.project.id` 或 `get.document.project.id` 读取的 `project_id`、对应的 `revision`、工程拍位 `beat` 和 `targets`。每个目标包含互不重复的轨道 ID `track` 和覆盖该拍位的片段实例标识 `clip_uid`。响应包含 `take_id` 和 `started_us`。 |
| `status` | 不传其他字段。返回 `active`，录制中还会返回本次录制信息、目标、音符计数和采集错误。 |
| `stop` | 传入 `take_id` 和开始时的 `project_id`、`revision`。返回 `recorded`、`changed` 和操作后的 `revision`。 |
| `cancel` | 除操作名外只传 `take_id`。不会编辑工程。 |
| `commit` | 传入开始录制所需的字段、完整的 `events` 列表和以微秒计的时长 `time_us`。一次请求即可完成，不会打开设备。 |

实时录制可全程省略 `time_us` 使用引擎时钟，也可在开始、每条输入和停止时传入同一单调时钟的微秒值。桌面端在输入入队前记录时间。引擎用 `Project.beat_at_seconds(Project.seconds_at(beat) + elapsed_seconds)` 分别换算每个起止点，截去超出目标片段末尾的部分，略过空区间。持续按住的触发器重复发来的按下消息会被忽略。不同触发器可以同时演奏同一音高。

在开始或提交时设置 `overlap`。默认的 `merge` 保留所有音符。选择 `replace` 时，引擎会整颗移除与录制区间重叠且音高相同的原音符。仅端点相接不算重叠。新录制的音符各自保留松开时间。即使共用同一乐句，也只编辑选定的片段实例。

引擎在接受和提交录制前检查工程 ID、修订号、源文本有效性、磁盘内容和片段实例标识。时间戳无效或超出事务预算会使整次录制失败。单个事务最多允许 8,192 次编辑，每个需要替换原音符的片段实例会占用一次删除操作。不会保存部分改动。

## 提交已记录的消息

在 CLI 中，将去掉 `op` 的参数传给 `velto midi_recording -`。用 `get` 返回的实际值替换示例中的工程 ID、修订号和目标。最多传入 16,384 条按时间排列的消息，使用明确的轨道 ID 和从零开始的相对时间戳。下面的请求在 50 毫秒空白后记录时长为 250 毫秒的输入。

```json
{"op":"midi_recording","action":"commit","project_id":"PROJECT_ID","revision":123,"beat":0,"targets":[{"track":"keys","clip_uid":"keys:first"}],"time_us":400000,"events":[{"action":"note_on","time_us":50000,"source":"trace","window":"main","trigger_id":"p1","target":"keys","channel":1,"note":64,"velocity":90},{"action":"note_off","time_us":300000,"source":"trace","window":"main","trigger_id":"p1"}]}
```

受信任的 Python 动作可调用 `ctx.midi.record(project_id, targets, events, beat=0, duration_us=400000)`。获批的清单需包含 `project.write`、`midi.write` 和 `actions.invoke`。读取 `ctx.project.id` 还需要 `project.read`。脚本只能按调用时的修订号单独提交自己提供的消息，不能与预览、其他动作或编辑混用，也不能查看或控制正在进行的实时录制。
