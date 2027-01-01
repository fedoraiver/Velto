# Reopening a plug-in editor after the desktop reconnects

English | [中文](f3b05d9d-e0fd-413d-9449-5d5b82f01211-editor-reconnect.zh.md)

## Symptom and cause

When opening Ample, the user reportedly saw "The desktop is no longer authorized for this plugin request." The cause of that incident remains unconfirmed. One path to this error exists in managed packages. [Desktop registration](../../engine/src/session/participants.rs) advances the authorization epoch on a new socket. [The worker](../../engine/src/session/plugin_host.rs) keeps its launch epoch. Opening a closed editor used the same check as a delayed state write, so even the same desktop could lose access after a disconnect.

## Correction

Keep the [original callback checks](b383084b-2226-472a-872c-a7019dca6593-deferred-draft-authority.md). On a verified desktop launch, retain the child identity, session, package, working copy, project grant and pinned device placement for the requested instance. Track grant changes separately from socket changes, including revocation and reinstatement while offline.

Only an explicit `control_plugin_editor` request with `action: open` can use [the reconnect checks](../../engine/src/session/plugin_editor/reconnect.rs). Verify the live child, current socket, unchanged scope, instance, fingerprint and worker generation. [The editor controller](../../engine/src/session/plugin_editor.rs) checks again before opening and when consuming the reply. This decision covers one window. It leaves other instances, native callbacks, automatic saves and shortcuts unauthorized under the old grant. Disconnect cancels pending decisions and clears automatic saving and [private bindings](../../engine/src/session/plugin_editor/bindings.rs).

If verification fails, reconnect the original desktop and try opening the editor again. Before stopping the group, use **Save plug-in state** for each affected instance and save the project. If saving fails, keep the group running. Stopping or restarting can discard unsaved edits. The engine never reloads a group to recover a window.

## Verification and limits

An isolated in-memory model reproduced the epoch mismatch and passed the reconnect and denial cases. Targeted formatting and whitespace checks passed. The Rust regressions under `editor_reconnect_` cover [offline reauthorization](../../engine/src/session/participants/tests.rs), [child replacement and late replies](../../engine/src/session/plugin_editor/reconnect.rs) and [parallel instances](../../engine/src/session/plugin_host.rs). The integrated Windows workspace built successfully. These tests passed alongside `native_callback_` and `embedded_editor_` in silent regressions covering reconnects, revoked and restored permissions, separate instances and late replies. We did not reconnect a live desktop or load Ample Ethno U. The original disconnect remains unexplained.
