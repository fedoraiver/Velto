# A failed plug-in group loses its original error

English | [中文](e9b11688-dee3-480d-b751-c4c21a8f241e-worker-failure-cause.zh.md)

## Symptom and reproduction

After one group exited and another timed out, the top-level error could describe only one of them. A later launch request could clear it. A failed retry could still leave the original checkpoint available with no explanation of what had happened. A rack inspection could also report another slot before the processor that failed.

## Cause and correction

The [host](../../engine/src/plugins/host/mod.rs) kept the checkpoint by generation but reported errors through a shared field. The [control pipe](../../engine/src/plugins/host/ipc.rs) also discarded transfer failures. A synchronous editor action or state request could consume the only error reply before the next poll. The poll then saw a closed pipe or a failed mapping.

Keep the bounded cause with the failed generation. Validate the reply token and deadline before using any worker detail. A mismatched token produces a local transfer error. Malformed JSON reports its category and location without quoting the frame. When the [mapping](../../engine/src/plugins/host/shared.rs) has already recorded a processor failure, keep that processor as the primary source even if the rack reports a different slot first.

Retain fatal synchronous control errors until polling can report them. Keep an ordinary editor refusal or a retryable state read on the live worker. Record abnormal [shutdown](../../engine/src/plugins/host/ipc/idle.rs) separately for each group. During [state rollback](../../engine/src/plugins/host/state.rs), retain each worker's own control failure. Attribute a structured VST3 error only to the matching group. A group can lose its worker because the project could not be published. Its checkpoint can then have no worker error even if it was the only group rolled back. After a lost save acknowledgement, use the published state for recovery. [Restart](../../engine/src/plugins/host/recovery.rs) still requires a separate authorization and verified readback.

## Verification and limits

Five silent checks reproduced a missing or replaced error on Windows x64. They covered two abnormal exits, a multi-group rollback, synchronous editor and capture requests alongside a healthy group, a lost capture confirmation and a processor failure during capture. The [IPC tests](../../engine/src/plugins/host/ipc/tests.rs) also check stale replies, processor attribution and failed retries. The [idle tests](../../engine/src/plugins/host/ipc/idle/tests.rs) inject an abnormal exit code after the fixture exits. The [host tests](../../engine/src/plugins/host/tests.rs) and [session tests](../../engine/src/session/plugin_host/state_tests.rs) check the recovery checkpoint and project history.

After the fix, all 49 selected engine tests passed with one test thread and again with four. Twelve recovery tests passed three additional runs with four threads. All seven selected desktop tests passed without opening a window. These Windows x64 checks used silent fixtures. Real plug-in failures, audio output and macOS behavior remain unverified.

Related cases · [A failed instrument reverts to the built-in sound](b1c39b3f-baeb-4ef0-a104-deec2488c0e9-instrument-fallback-after-crash.md) · [A worker crash goes unnoticed with Inspector closed](3c22084d-8299-4287-9946-d58bb4def2d0-missed-worker-failure.md)

## The desktop still showed the last global error

Fail two groups, then try to open the first device. The [launch queue](../../ui/src/plugin_launch.rs) could show the second group's error or only a generic warning. The lightweight editor page also omits failed groups, so losing the editor during opening hid the cause.

Read `failed[].error` for the matching instance and, when known, its generation. Keep the structured VST3 diagnostic alongside it. If an editor disappears, request one full host page for diagnosis. This read cannot open a replacement. The background notification, [Inspector](../../ui/src/plugins/hosts.rs) and [Reload drawer](../../ui/src/wrapper/controls.rs) now use the group's retained cause. A failure before a group exists may still have only the startup error. See also [catalog and start races](2bbec8a1-febd-446f-932c-be801161fbbb-cold-plugin-catalog.md).

Static review traced the fields from the host response to each consumer. Targeted Rust formatting, syntax, GUI path and whitespace checks passed. The new [reply fixtures](../../ui/src/plugin_launch/tests/recovery.rs), Inspector check and [Reload regression](../../ui/src/wrapper/controls/tests.rs) passed on macOS with synthetic responses. Real failures and native windows remain unverified.
