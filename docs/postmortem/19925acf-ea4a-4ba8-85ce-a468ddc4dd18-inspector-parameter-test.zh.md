# 检查器测试漏掉了参数同步步骤

[English](19925acf-ea4a-4ba8-85ce-a468ddc4dd18-inspector-parameter-test.md) | 中文

## 现象

[检查器无窗回归测试](../../ui/src/plugins/devices.rs)在检查**参数**标题的断言处失败。测试覆盖宿主报告没有原生编辑器时，CLAP 和 VST2 实例仍可使用的参数控件。单独运行这项测试也能复现。

## 缺失的准备步骤

[桌面](../../ui/src/main.rs)在绘制检查器前，会让参数视图与当前文档同步。[参数控件](../../ui/src/plugins/parameters.rs)在绘制前检查工程和修订号。测试提供了宿主状态，却跳过了文档同步，导致控件提前返回。

测试辅助函数 `frame_for` 现在会在每帧绘制前调用 `manager.parameters.sync(doc)`。生产代码中的检查和原有断言均保持不变。

## 验证与局限

单独运行 `inspector_keeps_parameters_when_clap_and_vst2_native_views_are_unavailable` 通过，随后匹配 `devices::tests::` 的 21 项测试全部通过。测试对两种格式分别检查标题、不可用提示，以及恢复支持前打开按钮是否隐藏。恢复支持后，再核对打开请求中的当前修订号、实例和代次。GUI 构建通过。模拟帧未覆盖真实插件或原生窗口。
