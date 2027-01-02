# Plug-in discovery or scanning prompted for confirmation on close

English | [中文](9f33b0fb-e019-45fb-8f0f-0423075d4a0c-plugin-catalog-exit.zh.md)

## Symptom and cause

Closing Studio during a background search or a module scan could show `Wait for plugin discovery or scanning to finish.` even in a clean project. The [desktop check](../../engine/src/session/plugin_host.rs) and [engine shutdown](../../engine/src/session/managed.rs) both used the same [work check](../../engine/src/session/managed_desktop.rs). It returned `work` for a busy catalog before it could check for live notes or unsaved plug-in state.

## Requirement change and safeguards

The user wanted to close Studio without a second confirmation for discovery or scanning alone. The engine still owns the job. Removing the check from both paths could let the engine exit before it collected the result.

The [close dialog](../../ui/src/titlebar/close.rs) still handles unsaved edits first. If other participants remain, the engine skips the probe and keeps the session available. Otherwise, `check_plugin_exit` ignores discovery and scanning but still reports other work, such as recording, before checking plug-in state.

After a normal desktop exit, `managed_release_blocked` still checks `discovery.busy()`. The [control loop](../../engine/src/main.rs) polls the session even without a new request. Once the [catalog worker](../../engine/src/plugins/mod.rs) finishes, polling joins it and clears the busy flag even on failure. The engine rechecks participants, pending work, unretained edits, the checkout and plug-in state before it exits. A busy catalog still prevents explicit closure from the Manager, sleep and idle shutdown of a headless session.

See also [how the engine identifies the last client](2adf464d-293c-4943-a777-5d097607b91b-last-project-client.md) and [why idle MIDI ports can stay connected](f1fdc81c-857d-4de4-853d-19646595b725-idle-midi-exit.md).

## Verification and limits

Static review of `74c91b45` confirmed that the desktop probe can return clear while engine release remains blocked. The [last-client tests](../../engine/src/session/managed/last_client_tests.rs) cover an empty search folder, a scan rejected during module identity validation before native loading, pending MIDI notes and a second client. A silent worker case checks that a changed plug-in still prevents exit after discovery finishes.

The discovery, failed scan and unsaved plug-in tests passed on Windows. Further tests exercise a client connected through completion, a simulated MIDI recording and an unretained independent edit. The tests poll the worker directly. They do not run the full control loop, a native scanner or a recording device.
