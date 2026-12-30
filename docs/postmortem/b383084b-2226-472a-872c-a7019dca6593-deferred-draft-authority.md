# Queued work outlives a desktop grant

English | [中文](b383084b-2226-472a-872c-a7019dca6593-deferred-draft-authority.zh.md)

## Symptom and cause

An asynchronous script, an export completion or a native editor event can arrive after a permission change. Checking the plugin generation or action catalog alone leaves the original grant unverified. The connection polling for completion can also differ from the initiator.

## Correction

[Automation](../../engine/src/automation/events.rs) retains the original authority and checks it before delivering events or applying results. [Native callbacks](../../engine/src/session/plugin_editor/bindings.rs) verify the desktop connection, actor, grant generation and actual history command. A new grant cannot reactivate a stale callback.

## Verification and limits

`draft_authority_for_worker_reads_and_completion_is_independent_of_selection`, `draft_authority_for_export_requires_original_epoch_and_current_command_grant` and `native_callback_cannot_reuse_a_worker_after_reauthorization` passed with simulated messages. Real exports, devices and plugin windows remain untested.
