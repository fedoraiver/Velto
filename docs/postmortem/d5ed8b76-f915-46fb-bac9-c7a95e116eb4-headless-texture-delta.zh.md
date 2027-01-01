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
