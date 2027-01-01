# A native editor flashes in a separate window before embedding

English | [中文](cde6e24a-ae3b-45dc-980b-93a436c1100d-embedded-editor-first-show.zh.md)

## Trigger and symptoms

Request a new embedded editor from the verified desktop. A separate frame could briefly appear and take focus while the Wrapper was still preparing its layout. Opening an editor explicitly in **External** is a separate, intentional way to show that frame.

## Cause and fix

The [VST2](../../engine/src/plugins/host/vst2/gui.rs), [CLAP](../../engine/src/plugins/host/clap/gui.rs) and [VST3](../../engine/src/plugins/host/native/editor.cpp) constructors called `ShowWindow` before the desktop had a measured destination. Sending a hide request later could not prevent the first appearance.

In `56f09253`, the [worker](../../engine/src/plugins/host/worker/rack.rs) controls when the frame appears. For an approved embedded launch it receives the private action `open_embedded`. The frame can report `editor_metrics` while hidden and refuses focus. A hidden surface keeps it waiting. [Placement](../../engine/src/plugins/host/worker/placement.rs) shows it after positioning and clipping a valid visible surface. Explicit standalone opens still show normally. A surface of `null` requests restoration, and a placement failure can also trigger a restore attempt.

The [session](../../engine/src/session/plugin_editor.rs) accepts an optional nonzero `embed_ticket` on `control_plugin_editor` actions `open` and `close`. Only a verified desktop can request deferred display. The ticket grants no approval. To cancel a new launch, match the connection, instance, generation and ticket. A late cancellation cannot close a pre-existing editor or one already handed over by the first accepted placement. A disconnected desktop loses its pending embedded launch.

**Original integration requirement.** Use private [IPC](../../engine/src/plugins/host/ipc.rs) version 14 and require `velto_vst3_editor_window_v2` in the [VST3 bridge](../../engine/src/plugins/host/native/bridge.cpp), [preflight](../../engine/src/plugins/host/bridge.rs) and [loader](../../engine/src/plugins/host/native.rs). An older bridge could still show the frame during construction. At `55451fdd`, the bridge still requires this export and the worker uses [IPC 22](2e217b91-7944-4692-ad78-c560963d9055-note-layout-version.md).

## Checks and limits

Static review confirmed removal of the three early show calls. The [worker simulation](../../engine/src/plugins/host/ipc/tests.rs) `embedded_editor_waits_for_visible_placement_and_can_restore_before_it` checks hidden measurements, invalid and hidden placements, focus, explicit restoration and a second editor. The [session tests](../../engine/src/session/plugin_editor/tests.rs) prefixed `embedded_editor_` cover approval, stale cancellation, disconnection and a busy sibling.

The embedded editor tests passed after integration. The native bridge binary was not exercised. First paint and foreground focus with real Windows plug-ins remain unverified.

Related cases · [A Wrapper opens at the wrong client size](849dd341-9616-4ee2-840d-37d14e6305a9-wrapper-client-size.md) · [Refocusing a hidden editor leaves it invisible](7a11085d-114c-488e-9abe-ae00e5384986-hidden-editor-focus.md)
