# egui 输入测试在断言后退出时中断

[English](d5ed8b76-f915-46fb-bac9-c7a95e116eb4-headless-texture-delta.md) | 中文

## 症状与复现

无头帧可能已生成正确几何，却在释放时失败。琴键、鼠标和时间码测试都出现过相同现象。

## 原因与修复

无头测试接收的 `TexturesDelta` 通常由渲染后端消费。收到帧后先清理未使用的纹理增量，再断言保留的输出，否则断言失败展开堆栈时可能再次触发异常。

## 多个模块的测试重复触发同一断言

在调用 `run_ui` 的辅助函数里清空 `output.textures_delta`，包括只用来定位控件的帧。保留图形、指针响应和发出的命令供断言检查。点击测试可能在释放首个布局帧时就已失败，此时还没有发出点击。

- **MIDI 控件。** Windows 上的 `ui/src/devices/console/tests.rs` 和 `ui/src/midi_chain/tests.rs` 共四项测试在释放帧时失败。`ebbe789b` 修复后，按完整名称逐项复验，四项均通过。另一次命令结构检查失败发生在这些夹具之外。
- **片段矩阵和五线谱。** Windows 上的 `ui/src/layout/session_view.rs`、`ui/src/session_view/tests.rs` 和 `ui/src/score/tests.rs` 共七项测试失败。`da5037b1` 在四处清理未消费的更新，保留原有选区、布局和模态输入断言。第二轮 15 项界面测试全部通过。
- **瞬态预览和插件。** macOS 上的 `ui/src/arrangement/transients/tests.rs` 反向提示测试失败。`85003375` 修复后，选定的九项界面测试全部通过。`ui/src/plugins/chain_presets/tests.rs` 的效果链预设夹具在首次运行前已由 `3c2d7e72` 修正，两项测试均通过。Windows 上的 `ui/src/preferences/plugin_trust.rs` 信任面板测试也在清理帧更新后通过。
- **轨道版本。** macOS 在 `201415de` 首轮选跑 16 项，通过 15 项。轨头测试丢弃了一项未应用的更新。`b1d9ecfe` 在 `ui/src/arrangement/track_versions/tests.rs` 的帧辅助函数读取图形前清理更新。`ed63ba0c` 另行修正测试里的所有权问题后，19 项全部通过，覆盖轨头点击、过期的松键事件和音符选区。
- **预防性改动。** 轨道分组和分轨测试分别在首次运行前通过 `be468a5b` 和 `d7ee7003` 清理了辅助函数中未消费的更新。两组无窗检查均通过。首次构建失败的原因是 egui 临时数据要求实现 `Default`。两组均未实际触发纹理释放失败。

## 验证与边界

修正后的模拟输入和时间码用例通过。检查指定名称的用例确实执行，且后续帧能完成。这里只验证测试夹具的资源归属，未验证 GPU 上传。

核对位置 · [piano.rs](../../ui/src/keyboard/tests/piano.rs) · `07435dc` · `9cfbab0` · `8a9ed1c`

相关案例 · [时间码边框撑满增高的传输栏](fbb47d36-171f-4e42-8c67-fe41c611dee2-timecode-stretched-frame.zh.md)

同一断言也曾中断协作面板的全部五项测试。逐帧清理纹理增量后，五项均在 159 项无头回归中通过。参见[面板测试](../../ui/src/collaboration.rs)。

[Finder 重开测试](../../ui/src/start_page/finder.rs)检查恢复窗口和聚焦命令后，也在释放帧时失败。改为先清理纹理增量，再读取视口输出后，所选的 13 项启动与 Finder 测试全部在无原生窗口的条件下通过。Finder 实际投递事件和前台激活仍待验证。

## 目录选择器的测试帧

[目录授权字段测试](../../ui/src/workbench/project_open.rs)在绘制首个模拟帧后也丢弃了非空的纹理变更。现在会明确清空该变更。`macos_grants_preserve_spaces_and_reject_multiline_picker_results` 无需打开原生选择器即可通过。

## RT21 混音快照菜单

[混音台工具栏测试](../../ui/src/panels/mixer/mix_snapshots/tests.rs)首次运行时三项均失败。释放首个模拟帧时还有一项纹理更新未应用，无窗夹具没有渲染器来处理它。`644f23b9` 中的 `Harness::frame` 在每次调用 `run_ui` 后清空 `output.textures_delta`，保留图形和命令供指针输入测试检查。

重新编译后，先列出三项 `mix_snapshots` 用例，再按完整名称逐项运行，三项均通过。模拟点击覆盖了保存所选轨道、比较同名快照后明确点击召回、修订号变化时取消删除，以及轨道 ID 被复用时阻止召回。原生窗口和 GPU 上传仍未验证。

## 合并桌面功能后的无窗测试帧

相同的释放断言也影响了 MIDI 控件、[片段矩阵](../../ui/src/session_view/tests.rs)、[五线谱](../../ui/src/score/tests.rs)、[信任面板](../../ui/src/preferences/plugin_trust.rs)、[轨道版本](../../ui/src/arrangement/track_versions/tests.rs)、[电平表](../../ui/src/panels/mixer/levels.rs)和[音符表情菜单](../../ui/src/curves/tests.rs)。无窗夹具收到帧后应立即清空纹理增量，再检查形状或处理下一次输入。[预设](../../ui/src/plugins/chain_presets/tests.rs)和分离夹具在静查阶段就做了同样的修正，修正前未运行相关帧。

轨道版本用例在 `b1d9ecfe` 修正后通过。Windows 电平表组由 9 项过 8 项变为 `83d26417` 后 9 项全过，音符表情组由 22 项过 21 项变为 `42ab31db` 后 22 项全过。`7816104a` 的 Windows 桌面和引擎选测 160 项全部通过。电平表与版本用例分别单独验证。这些检查覆盖无窗输入和释放，尚未验证原生渲染与 GPU 纹理上传。
