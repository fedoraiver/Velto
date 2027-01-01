# 导入、变换和导出曲线

[English](curve-io.md) | 中文

## 预览和提交

在有效工程中调用 `preview_curve_import`。下例在第 2 拍到第 6 拍之间放入两个周期，将同一个形状映射到轨道 `keys` 的两个参数。请选择在这段时间内空闲的目标。省略 `targets` 可预览全部路径，或只添加可复用的曲线源。

```json
{"op":"preview_curve_import",
 "input":{"format":"svg","text":"M0 1 Q0.5 0 1 1"},
 "options":{"start":2,"length":4,"repeat":2,"fold":"split"},
 "targets":[{"path":0,"target":"midi:keys:1:cc:1","from":20,"to":110},
            {"path":0,"target":"mock:keys:wet","from":80,"to":10}]}
```

`result.paths` 的每一项都含有索引 `index`、工程起始拍 `start` 和归一化的曲线源 `source`。绘制时，点的位置为 `start + beat`，要保留出段曲线和可能存在的 `incoming` 值。希望共享形状的目标应使用同一个路径索引。可选的 `from` 和 `to` 默认为目标原生取值范围的两端，也可以按降序指定。

检查预览后，将其中的 `revision` 和 `changes` 传给 [`edit_curves`](guide.zh.md)。引擎会校验整批映射，包括目标范围和实例重叠。一次撤销即可恢复所有曲线源和实例。修订号过期时提交会失败，请在工程变更后重新预览。丢弃预览不会改变工程、文件或历史记录。

## 输入和笔刷

传入一个 `input` 对象。读取包外文件时，请提供绝对路径，例如在 Windows 上可用 `{"format":"csv","path":"C:/Curves/stroke.csv"}`。粘贴时用 `text` 代替 `path`，由客户端操作剪贴板。对于程序生成的点列，传入 `{"format":"points","points":[[0,0],[1,1]]}`。

| 格式 | 输入 |
| --- | --- |
| `csv` 或 `txt` | 每行写一个值或一对时间和值。CSV 用逗号分隔，TXT 用空白字符分隔。可用相应分隔符写表头 `value`、`x,y`、`time,value` 或 `beat,value`。忽略空行和以 `#` 开头的行。 |
| `json` | 数字、点对或 `{"x":0,"y":1}` 对象组成的数组。列数须一致。 |
| `svg` | 原始路径数据或只含普通路径和分组的 SVG。曲线段会被采样。视框顶部映射到 1。无视框时按整幅图形的纵向范围映射。拉伸前每条输出路径占一拍。 |
| `png` | 仅支持导入本地静态 PNG 文件。沿像素边界提取轮廓，图像顶边对应 1，底边对应 0。拉伸前每条输出路径占一拍。 |
| `preset` | 版本为 1 的 `.velto-curve` 笔刷，包含经校验的原生曲线源，保留点 ID、控制柄、保持段和边界值。笔刷不包含目标绑定或权限。 |

对于 SVG，可通过 `options.fold` 选择处理方式。默认的 `split` 在垂直边和回折处拆分，将各段按 X 递增排列。`upper` 和 `lower` 分别沿每条子路径的上沿和下沿取值，包含交点。`progress` 按沿路径走过的距离展开，也能处理纯垂直笔画。不支持的元素、脚本、链接、样式、变换和文档类型声明都会导致导入失败。引擎不会加载外部资源。

## 提取 PNG 轮廓

下例提取不透明背景上最大深色图形的上沿。省略 `color` 即可只按不透明度筛选像素。

```json
{"op":"preview_curve_import","input":{"format":"png","path":"C:/Curves/outline.png"},
 "options":{"png":{"min_alpha":128,"color":[0,0,0],"tolerance":32,"largest_only":true},
            "fold":"upper","length":4},
 "targets":[{"path":0,"target":"track:keys:pan","from":1,"to":-1}]}
```

只选取不透明度达到 `min_alpha` 的像素。该阈值可设为 1 至 255，默认为 128。指定 RGB 颜色 `color` 后，每个 8 位通道的差值均不得超过 `tolerance`。容差可设为 0 至 255，默认为 32。对角相邻的像素相连。默认按从上到下、从左到右的扫描顺序提取全部轮廓，包括孔洞。`largest_only` 会在处理折返前选取围成面积最大的轮廓，面积相同时取第一个。

用 `progress` 沿完整的闭合轮廓展开。选择 `split`、`upper` 或 `lower` 时，引擎先将持续向左或向右的路径中每个垂直像素台阶替换为其中点。随后，引擎按 SVG 的折返规则处理各个轮廓。分配目标前，先在 `paths` 中确认输出路径的序号。

请使用不超过 4 MiB 的常规 `.png` 文件，每边最多 4096 像素，总计最多 4,194,304 像素。解码后的像素数据最多为 16 MiB，整个选区最多可包含 20,000 条外露的像素边。没有像素符合条件、文件为动画、解码错误或超出限制都会导致整次预览失败。脚本读取文件须同时获得 `project.read` 和 `files.read` 权限。

## 时间和形状

- **时间。** 数值采样的 `unit` 可选 `beats`、`seconds` 或 `milliseconds`。单列采样的 `sample_step` 默认为一个单位。用源坐标 `crop: [start,end]` 裁剪，保留插值补出的边界。第一个保留点对齐到工程拍 `start`，默认为零。要拉伸至选区，将 `length` 设为选区的拍数。省略时按工程时间映射保持原速。`repeat` 可取 1 至 128，指定的长度覆盖所有重复周期。
- **形状。** 用 `input_range` 指定对应零和一的两个输入值，超出范围的值会被截断。默认保留已归一化的值，其他数据按最小值和最大值映射。可用 `flip_x`、`flip_y` 和归一化输出范围 `range`，例如 `[0.1,0.9]`。放置、拉伸和纵向重映射原生笔刷时可精确保留形状。其他形状处理会先采样并返回 `sampled_preset: true`。
- **处理。** 设置 `blend: {"source":"rise","amount":0.75}` 后，在两个形状相对位置相同的地方，导入值占 75%。将 `smooth` 设为 0 至 1，使内部点向相邻点的平均值靠拢。可为 `x`（工程拍）和 `y`（归一化值）独立设置[量化网格](quantize.zh.md)。`merge` 可选 `last`、`average`、`minimum` 或 `maximum`。最后用 `simplify` 设定 0 至 1 的纵向误差容限，零表示不简化。

## 变换原生单位的点

调用 `preview_curve_transform` 时，将 `transform` 内的 `kind` 设为 `quantize`、`resample` 或 `staircase`，其余[协议字段](quantize.zh.md)放在同一层。下例在 4/4 拍中将两点合并到第 1 拍并吸附至 −6 dB。

```json
{"op":"preview_curve_transform","transform":{"kind":"quantize",
 "points":[{"id":"a","x":0.91,"y":-7.2},{"id":"b","x":1.04,"y":-4.4}],
 "x":{"grid":{"kind":"regular","interval":{"kind":"note","denominator":8}}},
 "y":{"grid":{"kind":"step","min":-90,"max":12,"step":1}},"merge":"average"}}
```

结果包含 `revision`、`points`、`generated_ids` 和 `interpolation`。该结果和每条导入路径都会报告输入点数 `input_count`、同拍冲突 `conflicts`、最大拍位置偏移 `max_shift` 以及输入拍位置上的最大绝对值误差 `max_error`。点变换的误差用原生单位表示，导入误差则比较平滑前的归一化值与最终形状。只在输入位置计算误差。这些操作不会保存工程。

## 导出和脚本权限

调用 `export_curve`，把 `source` 设为曲线源 ID 或直接传入预览形状，`format` 可选 `svg`、`csv`、`txt`、`json` 或 `preset`。省略 `path` 即可读取 `result.text`。保存笔刷可用 `{"op":"export_curve","source":"rise","format":"preset","path":"rise.velto-curve"}`。其他格式默认采样非线性段并包含曲线源终点。要等间隔采样，将 `interval` 设为正的源拍数。

导出时，相对路径从 `.veltopack` 文件所在的目录起算。请选择扩展名匹配的本地新文件。引擎拒绝向上遍历目录、文件流以及已存在的目标。文本须采用 UTF-8 编码，最大为 4 MiB。一次最多导入 64 条路径、含重复在内的 20,000 个采样点、128 项拟议修改，还须满足工程限制。SVG 解析或简化的计算量超限时会报错。

```python
def run(ctx):
    preview = ctx.preview_curve_import(
        {"format": "points", "points": [[0, 0], [0.5, 1], [1, 0]]},
        options={"start": 2, "length": 4},
        targets=[{"target": "midi:keys:1:cc:1"}],
    )
    brush = ctx.export_curve(preview.paths[0].source).text
    with ctx.transaction() as tx:
        tx.edit_curves(preview.changes)
    return brush
```

拥有 `project.read` 的脚本可预览导入、调用 `ctx.preview_curve_transform(kind, points, **options)` 和导出文本。文件导入还需要 `files.read`。每个任务最多读取 64 次，以上操作共用这个额度。曲线请求和工作进程最终响应各自上限为 1 MiB。提交需要 `project.write`。写文件需要 `project.read`、`files.write` 和 `actions.invoke`，应在预览和编辑之外单独调用 `ctx.export_curve("rise", path="rise.velto-curve")`。操作在任务成功结束时执行，不产生撤销记录。请只批准[可信脚本](automation.zh.md)。
