# 测试与验证

[English](TESTING.md) | 中文

[文档首页](../README.zh.md) · [模块地图](STRUCTURE.zh.md) · [开发约定](../../AGENTS.zh.md)

## 按改动选择检查

| 范围 | 测试入口 | 能验证什么 |
| --- | --- | --- |
| 工程语法与编辑 | [format.rs](../../engine/src/format.rs)、[edit.rs](../../engine/src/edit.rs) | 解析前向引用，验证取值范围和错误行号，检查局部编辑能否保留注释和 CRLF 换行。 |
| 文件变化与偏好 | [reload.rs](../../engine/src/reload.rs)、[settings.rs](../../engine/src/settings.rs) | 用临时文件验证替换、恢复、等长修改、无效设置和过期写入保护。 |
| 工程包入口与写回 | [Manager 测试](../../manager/src/manager/tests.rs)、[工作副本测试](../../engine/src/package_workspace/tests.rs) | 用模拟启动器验证仅接受工程包路径、独占新建和所有者身份申领。用临时工程包验证原包被替换后能否检测冲突并保留未保存的改动。 |
| 音频 | [audio.rs](../../engine/src/audio.rs)、[session.rs](../../engine/src/session.rs) | 在内存中逐帧检查定位、静音间隔、循环、64 声部上限和最新播放计划的交接。在 44.1、48 和 96 kHz 下，验证 `play` 在最后一个可播放帧能继续播放，到达末尾后能从头播放。 音频图测试检查总线路由、环路拒绝、稳定的计算顺序，以及实时输出和 WAV 的逐采样一致性。 |
| 操作清单与桥接 | [api.rs](../../engine/src/api.rs)、[mcp.rs](../../cli/src/mcp.rs) | 检查英文说明，解析每项工具的示例请求。检查工具转发，验证桥接服务会忽略初始化完成通知、拒绝覆盖 `op` 的尝试，且两者都不会转发给引擎。 |
| 编辑器本地状态 | [editor.rs](../../ui/src/editor.rs) | 验证未保存的草稿保留起始版本，操作面板可以按服务端清单接受参数。 |
| 多端共享状态 | [e2e.py](../../tools/e2e.py)、[live_tests.rs](../../ui/src/live_tests.rs) | 运行真实的引擎、命令行和 MCP 桥接。加上 `--gui` 后还会点击 egui 控件，并从另一个客户端核对改动。 |

## 无声验证插件历史

在 Windows x64 上使用 Python 3.10 或更高版本。在工作区根目录另开一个 PowerShell 会话，让下面的 Cargo 目录设置只影响本次检查。确认输出中列出了全部三个测试名。其他目标平台不编译无声 VST3 宿主进程。

```powershell
$env:CARGO_TARGET_DIR = Join-Path $PWD 'target/history-validation'
$env:CARGO_BUILD_BUILD_DIR = Join-Path $PWD 'target/history-build'
cargo test --locked -j 1 -p velto-engine -- --exact --test-threads=1 `
  session::plugin_history::parameters::tests::timeline::six_edits_round_trip_across_loopback_clients_and_the_silent_worker `
  session::plugin_history::parameters::tests::timeline::rejected_changes_preserve_redo_until_an_offline_branch_is_committed `
  session::plugin_editor::bindings::tests::private_matches_restore_the_first_gesture_without_recording_an_echo
```

[历史测试](../../engine/src/session/plugin_history/parameters/tests/timeline.rs)通过标有 CLI 和 MCP 的两个本机回环 WebSocket 连接访问同一个引擎会话，使用临时工程、设置和适配器注册表。离线适配器需要校验清单哈希并明确授予 `plugins.load` 权限。另一份受信任的清单用哈希锁定 Python 动作，将该动作开放给 MCP，并授予工程和插件的读写权限。

1. 把片段从第 0 拍移到第 4 拍。
2. 在模拟编辑器中，拖动一个 LFO 曲线点，连续经过三个位置再松开。工程中的深度自动化保持独立。
3. 将离线效果器的公开混合参数设为 0.75。
4. 把轨道增益从 −9 dB 提高到 −3 dB。
5. 通过 MCP 连接预览模块换位，再调用受信任的动作，将提交结果与预览对照。
6. 调用已保存的乐器预设，切换组件和控制器的两份状态字节。

两个客户端交替撤销六次，再交替重做六次。每一步都核对对象身份、位置、工程原文、两份状态字节以及撤销和重做是否可用。另一个用例检查同一脚本缺少 `plugins.write` 时是否被拒绝，也检查过期修订号、不兼容预设和已撤销的绑定。随后模拟恢复失败、离线重试和新编辑截断重做分支。[窗口框架测试](../../engine/src/session/plugin_editor/binding_tests.rs)通过私有绑定通道模拟快捷键匹配，检查恢复首次手势时是否多出历史条目。

这些测试使用自制数据和不加载原生模块、不执行音频处理的测试进程。测试不会打开系统窗口或音频设备，也不会运行独立的 CLI、MCP 桥接程序或真实插件。

构建工作区后，在 Windows x64 上运行 `python tools/plugin_tests.py`，可检查独立的 CLI 和 MCP 程序。这项[插件目录检查](../../tools/plugin_tests.py)在两个临时目录内分别放置只含文件头的 VST3 和 CLAP 样本，核对每种格式的目录授权，再交替使用两个客户端添加 CLAP 设备、撤销、重做并重新打开工程。查找和重启均不会授予加载模块的权限。

## 运行程序检查

准备好 `velto-engine` 和 `velto-cli` 的调试版后，在工作区根目录运行 `python .\tools\keymap_tests.py`。[键盘预设测试](../../tools/keymap_tests.py)使用临时工程、独立设置文件和空闲的本机回环端口。CLI 和 MCP 预览、保存并启用一套用户预设，受信任的 Python 动作按命令反查并修改快捷键。测试检查引擎是否拒绝未获授权的请求和携带过期 `settings_version` 的写入。第一次重启后，验证对两条快捷键的修改和删除是否保留。第二次重启后，验证主动清空的绑定列表是否仍为空。每次会话都核对工程文件、修订号以及撤销和重做的可用状态是否保持不变。

检查[共享曲线](../curve-links.zh.md)时，在工作区根目录运行以下命令。[跨客户端测试](../../tools/curve_tests.py)使用临时工程、独立设置、临时受信任脚本和本机回环端口，验证 CLI 和 MCP 编辑、脚本权限、撤销、重新打开工程和 MIDI 文件往返。两个 Rust 测试分别检查 MIDI 文件中的消息顺序和模拟接收端收到 CC 事件的时刻。这些检查均不会打开设备、播放工程或渲染音频。

```powershell
cargo build --locked -j 1 -p velto-engine -p velto
python .\tools\curve_tests.py
cargo test --locked -j 1 -p velto-engine -- --exact session::midi::control_tests::controls_rounding_to_one_tick_keep_chronology_and_same_beat_wire_order audio::controls::tests::mock_cc_sink_follows_linked_chain_seams_without_broadcasting_note_overrides
```

只做非音频联调时，先构建工作区，再运行 `python .\tools\e2e.py --no-audio --gui`。这条命令在临时引擎上验证设置、工程编辑、脚本权限、事务和键盘输入，跳过走带控制、播放、DSP 和文件渲染。省略 `--gui` 可跳过模拟桌面输入。

在工作区根目录执行以下命令。要运行引擎 `audio::tests` 模块中的测试，请用 `cargo test -p velto-engine --locked audio::tests`。完整流程会先构建可执行文件，再由 Python 脚本启动它们。

```powershell
cargo fmt --all --check
cargo test --workspace --locked
cargo build --workspace --locked
python .\tools\e2e.py --gui
```

1. Rust 单元测试使用 `#[test]` 和标准断言。普通工作区测试会显示 `live_gui_parity` 已忽略，因为它需要独立运行的临时引擎。
2. Python 脚本从 Cargo 调试输出目录启动引擎、CLI 和 MCP 桥接程序。该目录默认为 `target/debug`。脚本使用独立的工程、设置路径和端口。测试工程包时，启动参数传入临时 `.veltopack`，只在其工作副本中模拟原文变化。对照 CLI 和 MCP 的操作清单及错误响应，检查过期写入是否保持原文不变，并跨客户端验证编辑、撤销、重做和播放状态。出现语法错误时应保留上次有效编排。用有效文本替换工作副本原文后应清除诊断。完整测试还会验证轨道路由、量化、MIDI 文件往返和离线 WAV 导出。
3. 加上 `--gui` 后，脚本会设置 `VELTO_TEST_PORT` 并运行通常跳过的测试。测试给每项工具多传一个参数，将界面网络线程收到的响应与直连 WebSocket 收到的 `bad_request` 响应对照。随后在内存中渲染 egui，切换到简体中文，再从操作面板定位到第 1.5 拍（从 0 起算）。脚本通过 MCP 读回两项变化。

## 检查双语文档

激活[开发约定](../../AGENTS.zh.md)中的虚拟环境。核对两种语言并记录改动的章节后，执行以下检查。

```powershell
python -m unittest discover -s tools -p test_doc_sync.py
python .\tools\doc_sync.py
```

- [检查器测试](../../tools/test_doc_sync.py)创建临时仓库，验证缺失配对、结构差异、链接错误和章节哈希。[检查脚本](../../tools/doc_sync.py)再核对实际工作区。`--list` 只报告差异，不因文档失同步返回失败码。需要判断通过或失败时直接运行不带参数的命令。脚本会比较链接目标，锚点是否存在由 [review-docs](../../.agents/skills/review-docs/references/tooling.zh.md) 检查，翻译质量由审查者判断。
- [CI 工作流](../../.github/workflows/docs.yml)在推送和拉取请求时执行这两项文档检查。上面的程序检查需要单独运行。工作流没有设置覆盖率门槛。

## 哪些情况仍需手动检查

[界面测试](../../ui/src/live_tests.rs)操作内存中的控件。测试脚本只在多传参数的错误用例中调用 `play`，因此不会打开音频设备。[音频测试](../../engine/src/audio.rs)检查给定播放数据的确定性结果。验证实际窗口尺寸、系统字体或特定设备的出声效果时，请用启动脚本打开用 `pack_project` 创建的独立 `.veltopack`，指定独立端口和临时 `-Settings` 路径。
