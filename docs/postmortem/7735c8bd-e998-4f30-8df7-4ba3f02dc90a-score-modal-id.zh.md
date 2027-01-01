# 乐谱对话框的标识未能通过编译

[English](7735c8bd-e998-4f30-8df7-4ba3f02dc90a-score-modal-id.md) | 中文

## 触发条件与原因

在[工作台中注册五线谱面板](../../ui/src/main.rs)后，集成树首次编译[乐谱交换对话框](../../ui/src/score/exchange.rs)。Windows 调试构建在 `Id::new(("score-exchange", self.kind))` 处报 Rust 错误 `E0277`。此前对尚未注册的源文件进行格式检查时，未检查特征约束。

元组中的 `Kind` 实现了 `Hash`，却缺少本次构建中 egui 的 `AsId` 所要求的 `Debug`。这是编译缺陷。对话框的设计没有变化。

## 修复与验证

为 `Kind` 派生 `Debug`，保留原有标识组成。注册该面板的桌面端已通过 Windows 测试构建。[无窗口打印对话框测试](../../ui/src/score/tests.rs)两轮均通过，覆盖标识创建、取消和再次提交。尚未验证原生对话框和其他平台。

控件标识用于区分对话框类型。[重开乐谱对话框后的回复匹配](fcc68620-b981-4b5f-9401-88a93bcfa592-score-dialog-replies.zh.md)使用独立的请求票据。
