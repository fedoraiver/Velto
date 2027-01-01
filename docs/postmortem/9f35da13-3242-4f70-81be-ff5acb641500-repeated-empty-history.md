# Empty undo history crowds out real diagnostics

English | [中文](9f35da13-3242-4f70-81be-ff5acb641500-repeated-empty-history.zh.md)

## Trigger and cause

Repeated Undo or Redo requests after the last available edit filled **Recent messages** with copies of the warning `No history available.` The screenshot also showed a revision conflict between the repeated warnings. Each failed reply appended another entry to the 20-message list and queued a bubble, even when the same revision had already reported empty history. Requests already in flight can still fail after a control becomes disabled.

## Fix

[History feedback](../../ui/src/notifications/history.rs) limits repeated empty-history replies to one warning per revision. A successful project or settings history operation resets suppression. Other failures keep their engine diagnostic. The same [notification queue](../../ui/src/notifications.rs) supplies the history list and the bubble in the originating window.

## Requirement change

The request also added detailed success feedback. [Session history](../../engine/src/session/history.rs) keeps the creation revision and a bounded description of the committed edit with its source snapshot. Undo and Redo move the step together. [Selective undo](../../engine/src/session/changes.rs) returns the original description and creates its own inverse step. The [receipt](../../protocol/src/history.rs) contains no caller identity, request body, credentials or project text. When [purge](../../engine/src/session/resources/purge.rs) removes a neighboring snapshot, a surviving step may restore several edits. Its description then identifies a snapshot restoration.

Related case · [Undo stops advancing after a manual purge](3cf4e550-8f92-4767-a670-1eef33ffc34d-purge-stuck-undo.md)

## Requirement change for the Undo shortcut

After the last undo, the desktop already knew that both the project and local grid undo stacks were empty. [History routing](../../ui/src/workbench/grid_history.rs) returned the same result as when a command was pending. No request went to the engine, so there was no reply to trigger feedback.

Each new press of the [active Undo shortcut](../../ui/src/workbench.rs) on empty stacks now adds one `No history available.` entry to **Messages** and shows the same bubble at the pointer, even at the same revision. The desktop passes the input origin to `fail_from` without sending a command or writing preferences. It remembers the revision to suppress duplicate replies. Disconnection, a pending command or a pending save cannot trigger this warning. The order of project and grid steps stays the same.

## Checks and limits

[Notification tests](../../ui/src/notifications/tests.rs) include `empty_history_is_quiet_until_progress_and_other_errors_still_surface` and `confirmed_history_reaches_messages_and_origin_bubble_once`. [Session tests](../../engine/src/session/history/tests.rs) cover stack movement, failed saves, selective undo and delivery to the verified desktop. Static review traced both response paths to one notification call. The isolated session and desktop notification tests passed for the original fix.

For the shortcut change, `explicit_empty_undo_shortcuts_repeat_at_the_origin_without_writes` simulates the last project undo and two more presses at one revision. It checks the messages, bubble origin, duplicate replies and absence of writes. [Grid history tests](../../ui/src/workbench/grid_history/tests.rs) cover a rebound chord, cleared bindings, step order and temporarily unavailable history. Static inspection and targeted `rustfmt` and `doc_sync` checks passed. Compilation, execution of the updated tests and native window behavior remain unverified.
