# 曲线实例变换链

[English](curve-links.md) | 中文

## 复用同一个形状

从[共享曲线示例](guide.zh.md)开始。把下列修改放入 `preview_transaction.edits`，在外层提供当前版本号。用同一批修改提交事务，可一次撤销。直接调用 `edit_curves` 时需自行提供 `revision`。脚本拥有 `project.write` 权限时可使用 `tx.edit_curves(changes)`。读取工程和采样需要 `project.read` 权限。

```json
{"op":"edit_curves","changes":[
  {"action":"set_chain","id":"expr","chain":[
    {"id":"twice","enabled":true,"effect":{"op":"loop","cycles":2}},
    {"id":"flip","enabled":false,"effect":{"op":"invert"}},
    {"id":"depth","enabled":true,"effect":{"op":"strength","factor":0.5}}
  ]},
  {"action":"save_preset","id":"expr","preset":"pulse"}
]}
```

这里只改变表情曲线栏。在第 5 拍用 `sample_curve` 查询 `midi:keys:1:cc:11`，得到第二轮起点的值 45。原曲线源、调制和混响均不变。对应工程文本如下，用第一行替换原表情实例，再追加一行预设。

```text
curve_instance expr rise 2 6 midi:keys:1:cc:11 m2 45 125 stage twice on loop 2 stage flip off invert stage depth on strength 0.5
curve_preset pulse stage twice on loop 2 stage flip off invert stage depth on strength 0.5
```

每个变换的 ID 在链内唯一。调整数组顺序可重排变换，修改 `enabled` 可启用或旁路。用 `set_chain` 提交空数组即可清空。新建实例时也可以指定 `chain`。用 `query` 查询 `curve_instances` 或 `curve_presets` 可读取变换。实例的空变换链可以省略。

- `linked_copy` 需要原实例 `id`、新的 `instance` 和 `transform` ID，以及工程起始拍 `start`。副本共享输入源，拥有独立的变换链。同一批中可用 `update_instance` 调整副本的目标或时长。
- `detach` 需要 `id` 和新的 `source` ID，复制输入并保留变换链。`bake` 使用相同字段，复制生效后的形状并清空变换链。两者都会保留实例和映射的 ID，原曲线源也仍可复用。
- `save_preset` 把实例 `id` 上的非空变换链复制到新的 `preset` ID。`apply_preset` 将预设复制到实例 `id`。此后各自独立修改。`delete_preset` 只需要 `preset`。

## 变换参数

| 操作 | 字段 | 范围 | 效果 |
| --- | --- | --- | --- |
| `loop` | `cycles` | 2–256 | 在实例内放入指定次数的完整循环。接缝取下一轮的起点值，末端取最后一轮的终点值。 |
| `offset` | `amount` | −1–1 | 平移归一化数值。 |
| `invert` | — | — | 将每个数值变为 `1 − y`。 |
| `strength` | `factor` | 0–8 | 乘以归一化数值的缩放系数。 |
| `smooth` | `amount` | 0–1 | 按指定比例将内部点向两侧邻点的均值移动一次。 |
| `quantize_time` | `beats` | 1e-9–131072 | 以实例起点为原点，按工程拍量化局部位置。固定零点和源末尾，保留手柄在段内的相对时间。 |
| `quantize_value` | `step` | 1e-9–1 | 将归一化数值吸附到步长的整数倍。 |

变换按顺序作用于曲线源的点，然后映射到目标的原生单位。数值运算也会处理手柄、左极限和开关状态，每步结果限定在 0–1 内。时间冲突或工程拍精度不足以区分相邻点时会拒绝整批修改。每条链最多包含 16 个变换，含已旁路的变换。每个工程可保存 128 个预设。单条变换结果最多 20,000 个点，所有生效链的结果合计最多 80,000 个点。烘焙和解除共享生成的点还计入已有的工程存储上限，含轨道自动化在内共 20,000 个点。

## 在曲线编辑器中操作

打开焦点实例的**变换链**，可添加变换、勾选启用或上下移动。**应用变换链**提交草稿。**烘焙**、**保存预设**和**关联复制**也会同时提交待应用的修改，整批可一次撤销。选择预设会将其载入草稿。细线和可编辑的点表示原始输入，彩色路径和拾取工具使用生效结果。如果要保持其他实例不变，绘制前先选**编辑 → 设为独立实例**。

使用铅笔、直线、贝塞尔或阶梯笔时，在工具旁选择运算。在**样式**中调整间距、半径、张力和平滑强度。这些偏好会保存在本机。**一起编辑**会在同一批次中对每个不同的输入源各绘制一次。

对应的 `brush` 修改需要实例 `id`、`mode`、`amount`（0–1）和按局部拍排序、使用归一化数值的 `points` 数组。使用不带边界覆盖值的普通点。笔画包含最后一点，并连接到下一个原有点。`replace` 使用绘制的曲线段。`add`、`subtract`、`multiply`、`minimum`、`maximum` 和 `mix` 在两条曲线所有点的位置分别采样，用线性段或保持段连接结果。相减时从输入值中减去笔画值。混合按 `amount` 从输入值向笔画值插值。`smooth` 按 `amount` 在笔画范围内平滑已有内部点。其他模式忽略 `amount`。数值保持在 0–1 内。

## 共享一个坐标轴

在**变换链 → 共享坐标轴**中选择另一个实例和要跟随的坐标轴。要让表情曲线栏拥有独立数值并跟随调制的时间位置，可对指南中的示例应用下列修改。

```json
{"op":"edit_curves","changes":[
  {"action":"detach","id":"expr","source":"response"},
  {"action":"set_link","id":"expr","link":{"driver":"mod","axis":"time"}}
]}
```

在工程文本的原生映射范围后、各变换前写入 `link time mod` 或 `link value mod`。驱动实例提供变换前的原始输入。跟随实例保留自身的点 ID 和插值方式。`time` 使用驱动源中各点占源长度的相对位置。`value` 使用归一化数值、左极限和开关状态。跟随实例再应用自身的变换链，可编辑的输入保持不变。

两侧曲线源的点数必须相同，按顺序匹配。要改变点数，在同一批次中同时修改两侧。驱动实例自身不能跟随另一个坐标轴。发送 `set_link` 并指定 `link: null` 可恢复原始输入，发送 `detach` 可将联动后的形状保留在新源中。移除驱动实例前先解除联动。控制线程要反复读取时，每栏用 `Curves::effective_source` 准备一次，再把得到的形状传给 `CurveInstance::at_effective`。

## 跟随音符

对力度、MIDI 或模拟参数表情使用**变换链 → 跟随音符**。在目标轨道上选择音符实例，也可以选择音型某次重复中的音符。API 使用 `bind_note`，提供曲线实例 `id` 和音符实例 `note_id`，其值取自 `query` 的 `notes` 结果中的 `id` 字段。工程文本中用 `note OCCURRENCE_ID` 替代数字起始拍和时长。每次重新载入时，实例都会跟随该音符的起点和时长。删除音符或将其移到其他轨道之前，可把 `note_id` 设为 `null`，保留当前绝对范围。关联副本初始不绑定音符。

采样压力或弯音时，向 `sample_curve` 提供 `address`、工程拍 `beat` 和 `note_id`。采样力度时仅提供 `address` 和 `note_id`。仅对指定音符，绑定实例优先于全局曲线。同一和弦中的其他音符保留各自数值。查询 MIDI 或模拟参数时省略 ID 则只读取全局曲线。这些读取不会发送设备事件。

控制计划和 MIDI 文件写入器会为每个实例解析一次联动关系和已启用的变换。音符有独立力度曲线时，两者都优先使用该曲线。标准 MIDI 导出会写入全局 CC、压力和弯音。由于通道消息也会改变同一和弦中的其他音符，导出会跳过单个音符专属的控制器数据，工程仍会保留这些曲线。
