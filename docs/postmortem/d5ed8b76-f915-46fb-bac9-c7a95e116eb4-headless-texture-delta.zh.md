# egui 输入测试在断言后退出时中断

[English](d5ed8b76-f915-46fb-bac9-c7a95e116eb4-headless-texture-delta.md) | 中文

## 症状与复现

无头帧可能已生成正确几何，却在释放时失败。琴键、鼠标和时间码测试都出现过相同现象。

## 原因与修复

无头测试接收的 `TexturesDelta` 通常由渲染后端消费。收到帧后先清理未使用的纹理增量，再断言保留的输出，否则断言失败展开堆栈时可能再次触发异常。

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
