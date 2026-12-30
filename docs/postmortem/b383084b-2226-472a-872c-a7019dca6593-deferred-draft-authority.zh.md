# 排队的操作在桌面授权失效后才完成

[English](b383084b-2226-472a-872c-a7019dca6593-deferred-draft-authority.md) | 中文

## 症状与原因

权限变更后，异步脚本、导出完成通知或原生编辑器事件仍可能到达。只核对插件代次或动作目录会漏掉原始授权。轮询完成状态的连接也可能与发起者不同。

## 修正

[自动化模块](../../engine/src/automation/events.rs)保留发起时的授权信息，在交付事件或应用结果前复核。[原生回调](../../engine/src/session/plugin_editor/bindings.rs)核对桌面连接、身份、授权代次和实际历史命令。重新授权不会激活过期回调。

## 验证与限制

`draft_authority_for_worker_reads_and_completion_is_independent_of_selection`、`draft_authority_for_export_requires_original_epoch_and_current_command_grant` 和 `native_callback_cannot_reuse_a_worker_after_reauthorization` 的模拟消息测试已通过。未验证真实导出、设备或插件窗口。
