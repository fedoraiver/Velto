# 非音频性能基准

[English](performance.md) | 中文

桌面端的测量方法见[无窗口界面验收与帧耗时](gui-benchmark.zh.md)。该脚本独立运行，使用 Cargo 的离线模式构建 UI 测试程序。

## 记录和对比两次运行

请使用 Python 3.10 或更高版本、Git 和工作区的 Rust 工具链。[运行脚本](../tools/benchmark.py)仅使用 Python 标准库，通过 `cargo run --release --locked` 运行一个 [Rust 示例程序](../engine/examples/benchmark.rs)。在仓库根目录运行以下命令。要评估代码变更，请在同一台机器上先运行第一条命令，改完代码后再运行第二条。

```powershell
python .\tools\benchmark.py --output .\target\baseline.json
python .\tools\benchmark.py --baseline .\target\baseline.json --output .\target\current.json
python -m unittest discover -s tools -p test_benchmark.py
```

输入和输出的相对路径均以调用者的工作目录为准。省略 `--output` 时，脚本将结果写入仓库根目录下的 `target/benchmark.json`。基线和新报告应使用不同路径。要调整采样次数，请在两次运行时传入相同的 `--warmups` 和 `--samples` 参数。

## 各用例测量的内容

示例程序按固定规则生成只有一条轨道、一个片段的项目，并显式指定音符 ID。每次重复时，每个音符行都展开为一个音符。命令用例共用一个含 1,024 个音符的临时项目和独立设置文件，直接调用会话，无需监听端口。它们不会访问正在使用的项目、打开音频设备、播放或渲染。

| 用例 | 输入及计时范围 |
| --- | --- |
| `parse/<rows>x<repeat>` | 解析 64、1,024 或 16,384 行直接写出的音符，或把 64 行音符重复展开 256 次。后两种输入展开后的音符数相同。 |
| `preview/1`、`preview/128` | 预览一笔事务，按实例 ID 在同一片段上连续更新 1 个或 128 个音符的力度。计时包括暂存、重新解析、核对磁盘原文和生成完整预览响应。原文和修订号必须保持不变。 |
| `context/32` | 使用 `get_context` 解析 32 个音符实例 ID，只请求选区字段。 |
| `query/0`、`query/960` | 返回首尾各一页，每页 64 个音符，只取 `id` 和 `velocity` 字段。两次请求都要统计全部匹配的音符以返回 `total`。 |
| `condition/simple`、`condition/compound` | 求值单个焦点标志，或对包含布尔值、字符串和数值检查的复合快捷键条件求值。每批计时包含 2,048 次求值，以降低计时器开销。 |

Rust 使用 `Instant` 测量耗时。命令从请求解码完成后开始计时，到 `Session::dispatch_socket` 序列化完响应时结束。编译、启动、生成测试数据、初始化会话、准备请求和检查响应均在计时区间外。检查失败会终止运行。

## 阅读报告

默认每个用例先预热 10 次，丢弃预热结果后记录 51 个样本。`batch_ns` 保存各样本的耗时，单位为纳秒。除以 `batch` 即得每次操作的纳秒数。样本数为偶数时，中位数取中间两项的平均值。第 95 百分位数（p95）取从小到大排序后的第 `ceil(0.95 × samples)` 项，序号从 1 开始。条件求值报告的是各批次平均耗时的 p95。其他用例每个样本只计一次操作。

JSON 记录 Git 提交和工作区状态、操作系统、CPU、Rust 版本、输入规模和原始样本。`comparison.cases` 给出两个统计量各自的基线耗时和变化百分比。正值表示耗时增加。脚本不设置通过或失败的性能阈值。测量方法、基准程序哈希、采样次数、用例集合或输入规模不一致时，脚本会拒绝比较。运行环境不同时会给出警告。

请在相近负载下多次运行后再比较。后台编译、文件监听、文件系统缓存和 CPU 调度都会影响数据，尤其是 p95。结果不含网络和图形界面延迟。

## 同一份代码的两次测量

[示例报告](performance-sample.json)包含全部 11 个用例第二次运行的原始样本，以及第一次运行的中位数和 p95。两次均使用 `3f8fb74` 的引擎和协议代码，运行环境为 Windows x64、Intel Core i5-13400 和 Rust 1.100.1。采样时基准文件尚未提交，因此 `dirty` 为真。

测量期间还有其他构建任务在运行。同一份代码解析 1,024 行音符的中位耗时从 18.10 毫秒降到 6.50 毫秒，查询第一页的中位耗时却从 13.16 毫秒升到 15.66 毫秒。这些差异反映了两次运行间的波动。要判断代码改动的影响，请在机器空闲时重新采集基线。

## 离线对比多轮结果

[无声基线工具](../tools/silent_baseline.py)只读取已保存的结果，不启动 Velto，也不运行测试。每个 `--round` 代表同一构建、相同工作负载和机器条件下的一次独立采集。每份报告至少需要两轮。以下示例为每个构建各用两份混音台日志，每轮一份。报告须写到新路径。

```powershell
python .\tools\silent_baseline.py --help
python .\tools\silent_baseline.py --round before.json a.log --round before.json b.log --output base.json
python .\tools\silent_baseline.py --round after.json c.log --round after.json d.log --baseline base.json --regression-pct 10 --output report.json
```

- 如使用日志，在 `--help` 中查看完整测试名和环境说明 JSON 示例。用 `--exact --include-ignored --format pretty --color never --show-output` 逐项采集，每项测试的标准输出单独保存为 UTF-8 编码的 `.log` 或 `.txt`。采集全部 6 项测试需要 Windows x64。每轮附一份环境说明文件。示例中的 `before.json` 和 `after.json` 分别描述对应的构建。请如实记录环境、提交、工作树状态、机器负载和测试配置。
- 每轮还可附上[引擎](../tools/benchmark.py)和[图形界面](../tools/gui_benchmark.py)生成的计时 JSON，各一份。运行 `gui_benchmark.py` 时请用 `--conditions` 记录实际负载。若报告中保留了默认值 `unspecified`，请注明负载后重新采集。用 `silent_baseline.py --conditions` 为引擎报告补充缺失的负载说明。补充的说明须与输入中已有的说明一致。引擎保留 ns/op，图形界面保留 ns/frame。只使用计时 JSON 时无需另附环境说明文件。
- 对比的两组报告要轮数相同、条件相符。每个共同用例的方法、单位、批量和工作负载都要一致。工具合并样本后重新计算中位数和 p95。若某阶段输出的已是汇总值，每轮只计入一次该汇总值。少于 20 个样本时，`*` 表示 p95 取到了最大值。

`measured` 表示各测试场景内的实测耗时，首次布局与下一帧分开计时。`proxy` 表示编辑器的模拟计时结果。工具没有测量原生编辑器响应点击或显示在屏幕上所需的时间。退出码 1 表示缺少原有用例，或任一统计值的增幅严格超过阈值，默认阈值为 0%。判断是否由代码改动引起前，请先在稳定负载下复测。退出码 2 表示输入或输出错误。
