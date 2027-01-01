# 关闭或解绑失败后，编辑器失去了 Wrapper 标签页

[English](4c5ced6d-881a-4a73-a9ea-7ebe7bfd1729-wrapper-dismissal.md) | 中文

## 症状与复现

在命令队列已满或插件状态保存失败时关闭 Wrapper 标签页。另一种触发方式是通过工作区关闭 Wrapper，而工作进程拒绝解绑编辑器。此时标签页已经消失，原生编辑器却可能仍在后台打开并处于隐藏状态，用户失去了重试入口。

## 原因与修复

[窗口框架](../../ui/src/wrapper/frame.rs)在用户点击关闭时立即移除了标签页。[Wrapper](../../ui/src/wrapper.rs) 在关闭成功前就丢弃了视图，解绑请求一入队也不再跟踪。`67cdf4f` 让 `Wrapper::dismiss` 保留标签页和原有标题，阻止其他定位更新覆盖请求，并按请求编号、实例、宿主代次和修订号跟踪操作。

- 文档有效时，关闭标签页会发送 `control_plugin_editor`，动作为 `close`。自动保存可能让修订号增加一。如果回复表示仍在处理，需等同一代宿主报告 `editor_open: false` 且 `pending: false`。
- 工作区操作 `WrapperClose` 和文档报错时的标签页关闭操作都会发送带有 `surface: null` 的 `place_plugin_editor`，让编辑器恢复为独立窗口，避免触发自动保存。解绑仍在处理时，需等后续状态确认编辑器已关闭，或确认编辑器仍打开、定位已完成且没有定位错误。

丢弃过早发出的轮询。请求被拒绝或超时后显示错误，保留视图供用户重试。解绑失败后还要清除上次的定位记录，因为工作进程可能已经恢复了独立窗口。

## 校验与边界

静态核对 [Wrapper 模拟用例](../../ui/src/wrapper/tests.rs)确认两条路径都有独立的结果断言。

- `close_survives_queue_conflict_and_save_errors_until_the_matching_commit` 和 `deferred_close_waits_for_the_original_generation_to_close` 检查保存失败、过期回复和最终关闭。
- `workspace_detach_waits_for_the_worker_and_recovers_on_failure` 和 `stale_detach_poll_and_revision_change_cannot_forget_the_editor` 检查重试、轮询顺序和修订号变化。

本次记录未运行这些模拟用例，也未验证真实插件的状态保存和 Windows 实机上解绑被拒后的窗口恢复。

相关问题 · [再次聚焦后，隐藏的编辑器仍不可见](7a11085d-114c-488e-9abe-ae00e5384986-hidden-editor-focus.zh.md)
