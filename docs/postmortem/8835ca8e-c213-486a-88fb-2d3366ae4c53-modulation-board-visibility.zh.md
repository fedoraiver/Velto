# 调制器布局方法暴露混音台私有类型

[English](8835ca8e-c213-486a-88fb-2d3366ae4c53-modulation-board-visibility.md) | 中文

## 触发条件与原因

接入调制功能后，编译界面时 Rust 报出 `private_interfaces` 警告。[Board::sync_modulation](../../ui/src/panels/mixer/board.rs) 在整个 crate 内可见，但参数类型 `Metrics` 仅在混音台内可见。

## 修正与验证

唯一调用方是[混音台面板](../../ui/src/panels/mixer.rs)。将方法的可见范围缩小至与 `Metrics` 一致，布局细节留在混音台内，位置计算保持不变。通过界面编译日志复核警告。本项检查未验证原生显示器上的布局。

Windows 界面测试构建完成，未出现警告。调整可见范围后，五项调制及 VCA 无窗检查复验均通过。
