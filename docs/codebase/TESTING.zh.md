# 测试与验证

[English](TESTING.md) | 中文

[文档首页](../README.zh.md) · [模块地图](STRUCTURE.zh.md) · [开发约定](../../AGENTS.zh.md)

## 按改动选择检查

| 范围 | 测试入口 | 能验证什么 |
| --- | --- | --- |
| 工程语法与编辑 | [format.rs](../../engine/src/format.rs)、[edit.rs](../../engine/src/edit.rs) | 解析前向引用，验证取值范围和错误行号，检查局部编辑能否保留注释和 CRLF 换行。 |
| 文件变化与偏好 | [reload.rs](../../engine/src/reload.rs)、[settings.rs](../../engine/src/settings.rs) | 用临时文件验证替换、恢复、等长修改、无效设置和过期写入保护。 |
| 音频 | [audio.rs](../../engine/src/audio.rs)、[session.rs](../../engine/src/session.rs) | 在内存中逐帧检查定位、静音间隔、循环、64 声部上限和最新播放计划的交接。在 44.1、48 和 96 kHz 下，验证 `play` 在最后一个可播放帧能继续播放，到达末尾后能从头播放。 音频图测试检查总线路由、环路拒绝、稳定的计算顺序，以及实时输出和 WAV 的逐采样一致性。 |
| 操作清单与桥接 | [api.rs](../../engine/src/api.rs)、[mcp.rs](../../cli/src/mcp.rs) | 检查英文说明，解析每项工具的示例请求。检查工具转发，验证桥接服务会忽略初始化完成通知、拒绝覆盖 `op` 的尝试，且两者都不会转发给引擎。 |
| 编辑器本地状态 | [editor.rs](../../ui/src/editor.rs) | 验证未保存的草稿保留起始版本，操作面板可以按服务端清单接受参数。 |
| 多端共享状态 | [e2e.py](../../tools/e2e.py)、[live_tests.rs](../../ui/src/live_tests.rs) | 运行真实的引擎、命令行和 MCP 桥接。加上 `--gui` 后还会点击 egui 控件，并从另一个客户端核对改动。 |

## 运行程序检查

检查[共享曲线](../curve-links.zh.md)时，在工作区根目录运行以下命令。[跨客户端测试](../../tools/curve_tests.py)使用临时工程、独立设置、临时受信任脚本和本机回环端口，验证 CLI 和 MCP 编辑、脚本权限、撤销、重新打开工程和 MIDI 文件往返。两个 Rust 测试分别检查 MIDI 文件中的消息顺序和模拟接收端收到 CC 事件的时刻。这些检查均不会打开设备、播放工程或渲染音频。

```powershell
cargo build --locked -j 1 -p velto-engine -p velto
python .\tools\curve_tests.py
cargo test --locked -j 1 -p velto-engine -- --exact session::midi::control_tests::controls_rounding_to_one_tick_keep_chronology_and_same_beat_wire_order audio::controls::tests::mock_cc_sink_follows_linked_chain_seams_without_broadcasting_note_overrides
```

只做非音频联调时，先构建工作区，再运行 `python .\tools\e2e.py --no-audio --gui`。这条命令在临时引擎上验证设置、工程编辑、脚本权限、事务和键盘输入，跳过走带控制、播放、DSP 和文件渲染。省略 `--gui` 可跳过模拟桌面输入。

从工作区根目录执行。例如，只检查音频时可以运行 `cargo test -p velto-engine --locked audio::tests`。完整流程会在 Python 端到端程序使用可执行文件前先构建它们。

```powershell
cargo fmt --all --check
cargo test --workspace --locked
cargo build --workspace --locked
python .\tools\e2e.py --gui
```

1. Rust 单元测试使用 `#[test]` 和标准断言。普通工作区测试会显示 `live_gui_parity` 已忽略，因为它需要独立运行的临时引擎。
2. Python 端到端程序使用临时工程、独立设置路径和端口，启动 `target/debug` 下的引擎、命令行和 MCP 桥接。它对照 CLI 和 MCP 的操作清单及错误响应，检查过期写入是否保持文件原样，并跨客户端验证编辑、撤销、重做和播放状态。它还会检查出现语法错误后引擎是否保留上次有效编排，以及从外部用有效文本替换文件后是否清除诊断。还会验证工程切换、轨道路由、量化、MIDI 文件往返和离线 WAV 导出。
3. 加上 `--gui` 后，程序会设置 `VELTO_TEST_PORT` 并调用被忽略的测试。测试给每项工具多传一个参数，将界面网络线程收到的响应与直连 WebSocket 收到的 `bad_request` 响应对照。随后在内存中渲染 egui，切换到简体中文，再从操作面板定位到第 1.5 拍（从 0 起算）。端到端程序通过 MCP 读回两项变化。

## 检查双语文档

激活[开发约定](../../AGENTS.zh.md)中的虚拟环境。核对两种语言并记录改动的章节后，执行以下检查。

```powershell
python -m unittest discover -s tools -p test_doc_sync.py
python .\tools\doc_sync.py
```

- [检查器测试](../../tools/test_doc_sync.py)创建临时仓库，验证缺失配对、结构差异、链接错误和章节哈希。[检查脚本](../../tools/doc_sync.py)再核对实际工作区。`--list` 只报告差异，不因文档失同步返回失败码。需要判断通过或失败时直接运行不带参数的命令。脚本会比较链接目标，锚点是否存在由 [review-docs](../../.agents/skills/review-docs/references/tooling.zh.md) 检查，翻译质量由审查者判断。
- [CI 工作流](../../.github/workflows/docs.yml)在推送和拉取请求时执行这两项文档检查。上面的程序检查需要单独运行。工作流没有设置覆盖率门槛。

## 哪些情况仍需手动检查

[界面测试](../../ui/src/live_tests.rs)操作内存中的控件。端到端程序只在多传参数的错误用例中调用 `play`，因此不会打开音频设备。[音频测试](../../engine/src/audio.rs)检查给定播放数据的确定性结果。验证实际窗口尺寸、系统字体或特定设备的出声效果时，请用启动脚本打开工程副本，指定独立端口和临时 `-Settings` 路径。
