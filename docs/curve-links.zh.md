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
