# Queued work outlives a desktop grant

English | [中文](b383084b-2226-472a-872c-a7019dca6593-deferred-draft-authority.zh.md)

## Symptom and cause

An asynchronous script, an export completion or a native editor event can arrive after a permission change. Checking the plug-in generation or action catalog alone leaves the original grant unverified. The connection polling for completion can also differ from the initiator.

## Correction

[Automation](../../engine/src/automation/events.rs) retains the original authority and checks it before delivering events or applying results. [Native callbacks](../../engine/src/session/plugin_editor/bindings.rs) verify the desktop connection, actor, grant generation and actual history command. A new grant cannot reactivate a stale callback.

## Verification and limits

`draft_authority_for_worker_reads_and_completion_is_independent_of_selection`, `draft_authority_for_export_requires_original_epoch_and_current_command_grant` and `native_callback_cannot_reuse_a_worker_after_reauthorization` passed with simulated messages. Real exports, devices and plug-in windows remain untested.

## Missing media searches

A [batch search](../batch-relink.md) could finish under a later grant on the same connection and revision. [The engine](../../engine/src/session/media/relink.rs) binds its ticket to the initiating connection, actor, checkout, revision and grant epoch. [A desktop grant change](../../engine/src/session/participants.rs) cancels the pending search. The next snapshot returns a null ticket even when the desktop regained access before polling. [The media panel](../../ui/src/media/relink.rs) drops stale choices and rejects late responses by request number. This check is independent of [waveform cache invalidation](8bc12ae4-6a9f-4b91-ba33-16704d03db97-waveform-grant-changes.md).

[In-memory grant checks](../../engine/src/session/participants/tests.rs) cover revocation, reauthorization and switching workspaces without a revision change. [Panel checks](../../ui/src/media/relink/tests.rs) deliver stale poll and preview responses. [Snapshot checks](../../engine/src/session/media/relink/tests.rs) verify that another connection sees no ticket and that expiry clears it without changing the revision or media generation. These checks passed on macOS arm64. A live managed connection and account storage remain untested.

## Realtime exports without a monitored input

An output-only export used to omit the initiating connection because ownership was recorded only for monitored input. A desktop could lose permission, regain it on the same revision and leave the earlier attempt eligible to publish. [Reservations](../../engine/src/exports/realtime.rs) now bind every output and retry to the original connection and managed desktop grant generation. [Participant checks](../../engine/src/session/participants/local.rs) require global device and file access, plus edit access for monitoring and plug-in access for native execution. The polling connection cannot supply these rights. See also [Revocation between approval and publication](efef4565-3e03-423f-a155-a301fa3aad7a-realtime-export-publication.md).

In-memory checks `realtime_export_without_input_still_requires_original_desktop_and_epoch` and `realtime_export_checks_each_managed_capability_and_scope` passed on macOS arm64. They cover replacement, reauthorization and restricted grants. A live managed workspace and account storage remain unverified.
