# 撤销历史为空时，重复提示挤掉了真实诊断

[English](9f35da13-3242-4f70-81be-ff5acb641500-repeated-empty-history.md) | 中文

## 触发条件和原因

最后一个可用步骤耗尽后，反复请求撤销或重做会让“最近消息”充满 `No history available.`。截图中，这些重复警告之间还夹着一条修订冲突。即便同一修订已经报告过历史为空，每个失败响应仍会占用 20 条消息记录中的一个位置，并排入一个气泡。控件禁用后，已经发出的请求仍可能失败。

## 修复

[历史操作反馈](../../ui/src/notifications/history.rs)在同一修订下只报告一次历史为空。成功撤销或重做工程编辑或个人设置后，系统清除抑制状态。其他失败保留引擎的诊断。[同一个通知队列](../../ui/src/notifications.rs)同时向消息列表和发起操作的窗口气泡提供内容。

## 需求变更

这次需求还增加了成功操作的详细提示。[会话历史](../../engine/src/session/history.rs)将步骤创建时的修订号、长度受限的已提交编辑摘要和源文本快照一起保存。撤销和重做时三者一起移动。[选择性撤销](../../engine/src/session/changes.rs)返回原操作的摘要，同时为逆向编辑创建独立步骤。[回执](../../protocol/src/history.rs)不包含调用者身份、请求正文、凭据或工程文本。[清理资源](../../engine/src/session/resources/purge.rs)删除相邻快照后，保留的步骤可能一次恢复多项编辑。此时摘要会将其标为恢复快照。

相关案例 · [手动清理后撤销无法继续](3cf4e550-8f92-4767-a670-1eef33ffc34d-purge-stuck-undo.zh.md)

## 检查和限制

[通知测试](../../ui/src/notifications/tests.rs)包含 `empty_history_is_quiet_until_progress_and_other_errors_still_surface` 和 `confirmed_history_reaches_messages_and_origin_bubble_once`。[会话测试](../../engine/src/session/history/tests.rs)覆盖栈项移动、保存失败、选择性撤销和向已验证桌面端交付结果。静态检查确认两条响应路径都只调用一次通知。测试为隔离执行而编写，未在此工作树运行。原生窗口行为仍未验证。
