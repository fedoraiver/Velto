# 排队的操作在桌面授权失效后才完成

[English](b383084b-2226-472a-872c-a7019dca6593-deferred-draft-authority.md) | 中文

## 症状与原因

权限变更后，异步脚本、导出完成通知或原生编辑器事件仍可能到达。只核对插件代次或动作目录会漏掉原始授权。轮询完成状态的连接也可能与发起者不同。

## 修正

[自动化模块](../../engine/src/automation/events.rs)保留发起时的授权信息，在交付事件或应用结果前复核。[原生回调](../../engine/src/session/plugin_editor/bindings.rs)核对桌面连接、身份、授权代次和实际历史命令。重新授权不会激活过期回调。

## 验证与限制

`draft_authority_for_worker_reads_and_completion_is_independent_of_selection`、`draft_authority_for_export_requires_original_epoch_and_current_command_grant` 和 `native_callback_cannot_reuse_a_worker_after_reauthorization` 的模拟消息测试已通过。未验证真实导出、设备或插件窗口。

## 缺失素材搜索

同一连接、同一修订上的[批量搜索](../batch-relink.zh.md)可能在重新授权后才完成。[引擎](../../engine/src/session/media/relink.rs)把预览标识绑定到发起连接、身份、工作副本、修订和授权代次。[桌面授权变化](../../engine/src/session/participants.rs)会取消未完成的搜索。即使桌面在轮询前重新获得权限，下次快照中的预览标识也为空。[素材面板](../../ui/src/media/relink.rs)丢弃失效选择，并按请求序号拒绝迟到的回包。该检查独立于[波形缓存失效机制](8bc12ae4-6a9f-4b91-ba33-16704d03db97-waveform-grant-changes.zh.md)。

[内存授权检查](../../engine/src/session/participants/tests.rs)覆盖修订不变时的撤权、重新授权和工作区切换。[面板检查](../../ui/src/media/relink/tests.rs)模拟迟到的轮询和预览回包。[快照检查](../../engine/src/session/media/relink/tests.rs)验证其他连接看不到标识，且过期时即使修订和素材代次不变，标识也会清空。上述检查在 macOS arm64 上通过。尚未验证实际托管连接和账户存储。

## 未使用监听输入的实时导出

原逻辑只为监听输入记录归属，不含监听输入的导出漏记了发起连接。桌面端在同一修订上失去权限又重新获权后，先前的尝试仍可能发布文件。现在，[每个输出和每次重试的预约](../../engine/src/exports/realtime.rs)都会绑定原发起连接和托管桌面端的授权代次。[参与者检查](../../engine/src/session/participants/local.rs)要求具备覆盖整个工程的设备和文件权限，录入监听还需要编辑权限，运行原生插件还需要插件权限。轮询状态的连接不能代为授权。另见[批准与发布之间的撤权窗口](efef4565-3e03-423f-a155-a301fa3aad7a-realtime-export-publication.zh.md)。

内存检查 `realtime_export_without_input_still_requires_original_desktop_and_epoch` 和 `realtime_export_checks_each_managed_capability_and_scope` 在 macOS arm64 上通过，覆盖连接更换、重新授权和权限范围收窄。尚未验证实际托管工作区和账户存储。
