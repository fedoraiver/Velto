# A failed close or detach leaves an editor without its Wrapper tab

English | [中文](4c5ced6d-881a-4a73-a9ea-7ebe7bfd1729-wrapper-dismissal.zh.md)

## Symptoms and reproduction

Close a Wrapper tab while the command queue is full or the plug-in state save fails. Alternatively, dismiss the Wrapper through the workspace and let the worker refuse to detach its editor. The tab disappeared even though the native editor could still be open and hidden. The user lost the control needed to retry.

## Cause and fix

The [frame](../../ui/src/wrapper/frame.rs) removed a clicked tab immediately. The [Wrapper](../../ui/src/wrapper.rs) discarded the view before close succeeded and stopped tracking detach as soon as the request entered the queue. In `67cdf4f`, `Wrapper::dismiss` keeps the tab and its title available, blocks competing placement updates and tracks each request by ticket, instance, generation and revision.

- Closing a tab with a valid document sends `control_plugin_editor` with action `close`. Auto-save may advance the revision by one. If the reply is pending, wait for the same generation to report `editor_open: false` and `pending: false`.
- The workspace action `WrapperClose` and tab dismissal with a document error send `place_plugin_editor` with `surface: null` to restore the independent window without triggering auto-save. For a pending detach, wait for a later status confirming closure or an open editor with placement complete and no placement error.

Discard older polls. On rejection or timeout, display the error and keep the view available for retry. After a failed detach, invalidate the last placement because the worker may already have restored the window.

## Checks and limits

Static inspection of the [Wrapper simulations](../../ui/src/wrapper/tests.rs) confirmed separate assertions for both outcomes.

- `close_survives_queue_conflict_and_save_errors_until_the_matching_commit` and `deferred_close_waits_for_the_original_generation_to_close` check failed saves, stale replies and final closure.
- `workspace_detach_waits_for_the_worker_and_recovers_on_failure` and `stale_detach_poll_and_revision_change_cannot_forget_the_editor` check retry, poll ordering and revision changes.

These simulations were not run for this record. Real plug-in saves and Windows window restoration after a refusal remain unverified.

Related case · [Refocusing a hidden editor leaves it invisible](7a11085d-114c-488e-9abe-ae00e5384986-hidden-editor-focus.md)
