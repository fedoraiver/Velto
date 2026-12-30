# 撤销历史为空时，重复提示挤掉了真实诊断

[English](9f35da13-3242-4f70-81be-ff5acb641500-repeated-empty-history.md) | 中文

## 触发条件和原因

最后一个可用步骤耗尽后，反复请求撤销或重做会让“最近消息”充满 `No history available.`。截图中，这些重复警告之间还夹着一条修订冲突。即便同一修订已经报告过历史为空，每个失败响应仍会占用 20 条消息记录中的一个位置，并排入一个气泡。控件禁用后，已经发出的请求仍可能失败。

## 修复

引擎在同一修订下反复返回“历史为空”错误时，[历史操作反馈](../../ui/src/notifications/history.rs)只显示一次警告。成功撤销或重做工程编辑或个人设置后，系统清除抑制状态。其他失败保留引擎的诊断。[同一个通知队列](../../ui/src/notifications.rs)同时向消息列表和发起操作的窗口气泡提供内容。

## 需求变更

这次需求还增加了成功操作的详细提示。[会话历史](../../engine/src/session/history.rs)将步骤创建时的修订号、长度受限的已提交编辑摘要和源文本快照一起保存。撤销和重做时三者一起移动。[选择性撤销](../../engine/src/session/changes.rs)返回原操作的摘要，同时为逆向编辑创建独立步骤。[回执](../../protocol/src/history.rs)不包含调用者身份、请求正文、凭据或工程文本。[清理资源](../../engine/src/session/resources/purge.rs)删除相邻快照后，保留的步骤可能一次恢复多项编辑。此时摘要会将其标为恢复快照。

相关案例 · [手动清理后撤销无法继续](3cf4e550-8f92-4767-a670-1eef33ffc34d-purge-stuck-undo.zh.md)

## 撤销快捷键的需求变更

撤销最后一步后，桌面端已经知道工程和本地网格的撤销栈都为空。[历史操作的路由逻辑](../../ui/src/workbench/grid_history.rs)却返回了与命令未决时相同的结果。桌面端没有向引擎发送请求，也就没有响应来触发提示。

现在，两个撤销栈都为空时，每次独立按下[当前生效的撤销快捷键](../../ui/src/workbench.rs)，都会在“消息”中新增一条“没有可用的历史记录。”，并在指针处显示相同的气泡。同一修订下再次按键也会收到提示。桌面端将输入来源传给 `fail_from`，无需发送命令或写入偏好设置。系统仍按修订号过滤重复响应。断线、命令未决或等待保存时都不会触发这条提示。工程和网格步骤的先后顺序保持不变。

## 检查和限制

[通知测试](../../ui/src/notifications/tests.rs)包含 `empty_history_is_quiet_until_progress_and_other_errors_still_surface` 和 `confirmed_history_reaches_messages_and_origin_bubble_once`。[会话测试](../../engine/src/session/history/tests.rs)覆盖栈项移动、保存失败、选择性撤销和向已验证桌面端交付结果。静态检查确认两条响应路径都只调用一次通知。最初修复时，隔离会话和桌面通知测试已通过。

针对快捷键需求变更，`explicit_empty_undo_shortcuts_repeat_at_the_origin_without_writes` 模拟撤销最后一步工程编辑，随后在同一修订下再按两次快捷键，检查消息、气泡来源、重复响应以及是否产生写入。[网格历史测试](../../ui/src/workbench/grid_history/tests.rs)覆盖改绑的组合键、清空绑定、步骤顺序和历史暂不可用的情况。静态检查及定向 `rustfmt` 和 `doc_sync` 检查已通过。编译、更新后的测试和原生窗口行为仍待验证。
