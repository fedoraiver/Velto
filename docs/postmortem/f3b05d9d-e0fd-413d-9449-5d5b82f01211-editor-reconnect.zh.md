# 桌面重连后重新打开插件编辑器

[English](f3b05d9d-e0fd-413d-9449-5d5b82f01211-editor-reconnect.md) | 中文

## 症状与原因

用户报告打开 Ample 时出现“The desktop is no longer authorized for this plugin request.”。现场原因尚未确认。托管工程包中有一条路径会产生这条错误。新连接[注册桌面](../../engine/src/session/participants.rs)时会推进授权代次，而[宿主进程](../../engine/src/session/plugin_host.rs)保留启动时的授权代次。过去重新打开已关闭的编辑器与延迟写入状态共用同一项检查，因此即使是原桌面，断线后也可能无法重新开窗。

## 修正

保留[原有的回调检查](b383084b-2226-472a-872c-a7019dca6593-deferred-draft-authority.zh.md)。已验证的桌面请求启动宿主时，为指定实例记录桌面子进程身份、会话、工程包、工作副本、工程授权和锁定指纹的设备位置。分别跟踪权限和连接的变化，包括桌面离线期间撤权后重新授权的情况。

只有显式发送 `action: open` 的 `control_plugin_editor` 请求才能使用[重连检查](../../engine/src/session/plugin_editor/reconnect.rs)。核验仍在运行的子进程、当前连接、未变更的授权范围、实例、指纹和宿主代次。[编辑器控制器](../../engine/src/session/plugin_editor.rs)在开窗前和接收回包时再次核验。这次许可仅覆盖一个窗口。同组其他实例、原生回调、自动保存和快捷键都不能借此恢复旧授权。断线时取消待处理的审批，清除自动保存和[私有快捷键绑定](../../engine/src/session/plugin_editor/bindings.rs)。

如果核验失败，先让原桌面重新连接，再尝试打开编辑器。停组前，对每个受影响的实例执行**保存插件状态**，然后保存工程。如果保存失败，保持宿主组运行。停组或重启可能导致未保存的编辑丢失。引擎不会为了恢复窗口自动重载宿主组。

## 验证与限制

隔离内存模型复现了授权代次不匹配，重连和拒绝场景均通过。定向格式和空白检查通过。`editor_reconnect_` 下的 Rust 回归用例覆盖[离线重授](../../engine/src/session/participants/tests.rs)、[子进程更换与迟到回包](../../engine/src/session/plugin_editor/reconnect.rs)和[并行实例](../../engine/src/session/plugin_host.rs)。集成后的 Windows 工作区构建通过。上述用例与 `native_callback_`、`embedded_editor_` 的无声回归均通过，覆盖断线后重新打开、撤权再授、独立实例和旧回包。没有重连实际桌面或加载 Ample Ethno U，最初断线的原因仍未知。
