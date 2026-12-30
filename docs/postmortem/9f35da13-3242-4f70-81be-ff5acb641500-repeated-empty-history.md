# Empty undo history crowds out real diagnostics

English | [中文](9f35da13-3242-4f70-81be-ff5acb641500-repeated-empty-history.zh.md)

## Trigger and cause

Repeated Undo or Redo requests after the last available edit filled **Recent messages** with `No history available.`. The screenshot also showed a revision conflict between the repeated warnings. Each failed reply appended another entry to the 20-message list and queued a bubble, even when the same revision had already reported empty history. Requests already in flight can still fail after a control becomes disabled.

## Fix

[History feedback](../../ui/src/notifications/history.rs) reports the empty-history diagnostic once per revision. A successful project or settings history operation resets suppression. Other failures keep their engine diagnostic. The same [notification queue](../../ui/src/notifications.rs) supplies the history list and the bubble in the originating window.

## Requirement change

The request also added detailed success feedback. [Session history](../../engine/src/session/history.rs) keeps the creation revision and a bounded description of the committed edit with its source snapshot. Undo and Redo move the step together. [Selective undo](../../engine/src/session/changes.rs) returns the original description and creates its own inverse step. The [receipt](../../protocol/src/history.rs) contains no caller identity, request body, credentials or project text. When [purge](../../engine/src/session/resources/purge.rs) removes a neighboring snapshot, a surviving step may restore several edits. Its description then identifies a snapshot restoration.

Related case · [Undo stops advancing after a manual purge](3cf4e550-8f92-4767-a670-1eef33ffc34d-purge-stuck-undo.md)

## Checks and limits

[Notification tests](../../ui/src/notifications/tests.rs) include `empty_history_is_quiet_until_progress_and_other_errors_still_surface` and `confirmed_history_reaches_messages_and_origin_bubble_once`. [Session tests](../../engine/src/session/history/tests.rs) cover stack movement, failed saves, selective undo and delivery to the verified desktop. Static review traced both response paths to one notification call. The tests were written for isolated execution and were not run in this worktree. Native window behavior remains unverified.
