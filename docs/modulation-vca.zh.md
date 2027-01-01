# 混音台中的调制与 VCA 编组

[English](modulation-vca.md) | 中文

## 连接调制器

在**混音台**中打开**调制**。窄面板的中文按钮也显示为**调制**。添加 **+ LFO** 产生周期变化，或添加 **+ 包络跟随器** 跟随轨道。选择检测轨及推子前或推子后取样点。从源节点的输出端拖线到轨道增益、声像或另一个调制器的兼容输入端。选中连线后可调节深度、反转极性、旁通或断开。删除节点也会删除它的连线。

LFO 可选正弦波、三角波、锯齿波或方波。频率范围为 0.01 至 40 Hz，相位以周期为单位，振幅范围为 0 至 1。包络跟随器取两声道绝对值中的较大值，灵敏度范围为 0 至 16，起音和释放时间均为 0 至 5,000 毫秒。每个工程最多有 16 个节点和 48 条连线。推子前信号可以控制本轨推子。引擎会拒绝推子后反馈环，包括经过发送或已旁通连线的环路。

## 调节编组

在**混音台**中打开 **VCA**。如果已有编组，请先选择**新建 VCA**。填写名称，勾选成员轨道并选择**建立 VCA**。每轨最多属于一个 VCA，还可以独立加入轨道编辑组。移除最后一个成员后，组及其自动化仍保留。**解组**会移除成员关系和组自动化点，并保留轨道。

两轨增益为 −4 和 −8 dB 时，组偏置 +6 dB 后分别为 +2 和 −2 dB。每个推子的范围为 −90 至 +12 dB。引擎读取轨道自动化和共享曲线，按目标单位加入调制并限制轨道值。最后，引擎将两个声道的信号都乘以组增益。总增益可达 +24 dB。推子前发送保持不变。**M** 使推子后输出静音。**暂停 VCA** 同时旁路组增益和静音。

在**自动化**中于播放头处添加点，再编辑拍位、增益和出点曲线。播放时从第一个点起替代基值。线性段按 dB 插值，保持段沿用前一个值，最后一个点之后保持该值。混音快照独立召回已保存的轨道设置，不改变 VCA 成员关系或调制。

## 工程源文本与命令

工程已有 `keys` 和 `bass` 两轨时，可在 `finish` 前的工程顶层加入以下声明。整个工程仅有一条 `modulation` 声明，JSON 对象写在同一行。轨道可以稍后定义。

```text
modulation {"nodes":[{"id":"osc","source":{"kind":"lfo","waveform":"sine","rate_hz":2,"phase":0,"amplitude":1}}],"connections":[{"id":"move","source":"osc","target":"track:keys:pan","depth":0.5,"inverted":false,"bypass":false}]}
vca kit "Kit" -3 active live
  member keys
  member bass
  point gain lift 4 -2 linear
  point gain top 8 0 hold
end
```

每次写入使用当前修订号。产生变更的单次编辑或已提交事务各占一步撤销。`preview_transaction` 和 `transaction` 仅在外层传入修订号。脚本查看工程需要 `project.read`，编辑需要 `project.write`。托管会话中修改定义需要全局编辑和结构权限。写入参数需要全局编辑权限，即使调用方已覆盖所有当前成员。

| 操作 | 输入与结果 |
| --- | --- |
| `edit_modulation` | 用完整节点和连线替换 `modulation`，保留稳定 ID。删除检测轨或目标轨之前先解除引用。 |
| `edit_vca` | 传入 `action` 和 `id`。`create` 需要名称，`update` 提供要改的字段，`delete` 只需指定 ID。字段包括 `tracks`（整体替换）、`gain_db`、`mute` 和 `paused`。 |
| `query`、`get_parameter`、`set_parameter` | 通过 `parameters` 发现参数。地址示例有 `modulator:osc:rate_hz`、`modulation:move:depth`、`vca:kit:gain`、`vca:kit:mute` 和 `vca:kit:paused`。可按从零起算的拍位读取 VCA 增益。实时 `status.modulation` 依声明顺序先列节点输出，再列各条连线的目标生效值。 |
| `edit_automation` | 按地址和点 ID 添加、更新或删除 VCA 增益点。使用 `set_parameter` 录入时，以工程拍为单位传入 `record_at`。通过 `automation` 查询保存的点。 |

## 时序与导出

调用 `get_context` 并传入 `fields:["graph"]` 可查看并行任务。`graph.channel_levels` 中的通道 ID 遵循与调度器一致的调制依赖。上游检测轨可能让下游总线推迟到更晚的层级。空层保留控制步骤的位置。`graph.order` 仍表示稳定的求和顺序。

引擎在播放前准备控制延迟，使每个目标的调制与音频对应同一工程帧。检测信号较晚时，受控轨道的推子后路径会相应延迟。分轨保留组偏置及必要的检测路径，同时排除这些路径的独立干声输出。冻结与合并所用的临时源会移除调制和 VCA，使实时混音只应用一次。

Windows 元数据检查已通过，覆盖检测轨的上游输入、轨序反转、两种分轨隔离结果和无调制对照。检查只比对通道 ID 和层号，未执行音频图。
