# 轨道组对话框取出草稿时编译失败

[English](bff8e2db-f20a-47c2-84b4-9c4015408ec5-track-group-dialog-draft.md) | 中文

## 触发条件与原因

首轮界面测试编译在 `remove_temp::<Draft>` 处报 Rust 错误 `E0277`。锁定的 egui 0.36.2 在取出临时存储的值时要求该类型实现 `Default`。对话框原来只实现了根据实际轨道和修订号构造草稿的逻辑。

## 修复

为[对话框草稿](../../ui/src/arrangement/track_groups.rs)派生 `Default`。打开编辑器时仍用当前选区调用 `Draft::new`。草稿缺失或已过期时不会产生编辑请求。无头测试的辅助函数还会按[这项 egui 输入测试的处理方式](d5ed8b76-f915-46fb-bac9-c7a95e116eb4-headless-texture-delta.zh.md)清空未消费的纹理变化，以防测试在断言通过后中止。

## 验证与范围

第二轮离线测试编译成功。三项[对话框测试](../../ui/src/arrangement/track_groups/tests.rs)均通过，包括应用本地草稿及在修订号变化后丢弃草稿。[轨头菜单测试](../../ui/src/arrangement/track_groups/header_tests.rs)也验证了暂停、恢复和解组。未启动原生窗口或图形后端。

## 音源分离菜单目标

[音源分离菜单](../../ui/src/media/separation.rs)首次离线编译界面测试时也遇到 `E0277`。其目标包含实际拍区间。存入与取出时现在都使用 `Option<Target>`，空值不会产生虚构的片段。打开面板前，先核对文件、工程、修订号、当前片段 UID、边界和可用条件。[菜单回归](../../ui/src/media/separation/tests.rs)覆盖目标缺失、过期和冻结的情况，并检查有效选择只能取用一次。无窗点击辅助函数也在检查绘制形状之前清空纹理更新。随后 macOS arm64 离线测试编译成功，菜单回归和无窗范围与路径检查均通过。原生菜单尚未验证。
