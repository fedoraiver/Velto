# A slow native editor takes down a healthy plug-in host

English | [中文](5d57643b-0145-4279-8e64-e39b873bccb8-slow-plugin-editor.zh.md)

## Symptoms and reproduction

Add a large instrument and let Velto open its native editor. The Inspector may report `Plugin worker stopped or lost synchronization` and show no verified checkpoint. The [engine](../../engine/src/plugins/host/mod.rs) falls back to silence for the failed instrument. A separate `Plugin control timeout or invalid response` message alone cannot identify which control call failed. Time initial loading, view creation and idle replies separately.

On an isolated Windows x64 desktop, the Pianoverse 1.0.11 VST3 worker took 1.69 seconds to start and 12.44 seconds to open its native view. When the controller waited for the reply, the view opened, the worker answered 45 idle requests and the view closed cleanly. No audio blocks were submitted.

## Cause and fix

The old editor call blocked the session for up to two seconds. On timeout it marked the shared mapping as failed. The next poll reported a lost worker even if the plug-in was still building its window. Initialization also had a 12-second limit. The desktop counted time in the queue against one 60-second deadline for the entire request.

Give initialization and editor opening separate 120-second limits. Dispatch an approved open once, poll without blocking and accept only the matching reply. Keep the two-second deadline for routine control calls. Start the desktop timer when the request reaches the front and renew it only on entry to a new loading phase. A cancellation during native construction closes the returned view without enabling shortcuts. A retired host cannot transfer that request to its replacement.

The user also requested a simpler **Stop group** label. Keep the generation in the control identity and outgoing command so releasing the mouse after a restart cannot stop a different group.

## Checks and limits

- [Session tests](../../engine/src/session/plugin_host/state_tests.rs) delay a simulated open by 2.2 seconds. The old code failed with `open blocked the control thread`. Require a prompt return, a pending status, an open sibling editor and eventual success on the same generation. Cancel a separate open and check that only its window closes.
- [Worker checks](../../engine/src/plugins/host/ipc/tests.rs) force an expired opening deadline, check that idle remains bounded, and exercise [reply validation](../../engine/src/plugins/host/ipc.rs). Check [session completion](../../engine/src/session/plugin_editor.rs) before arming shortcuts.
- [Launch queue tests](../../ui/src/plugin_launch/tests.rs) cover independent deadlines in the [desktop queue](../../ui/src/plugin_launch.rs). [Inspector tests](../../ui/src/plugins/devices.rs) press before a restart and release over the same label after it. See also [Adding B cancels the pending editor for A](779f680f-605c-40d8-9bfa-1766abf6a37a-second-placement-cancels-first.md).

All 39 targeted engine checks and 29 headless desktop checks passed after the change. On a second isolated run, the patched controller and the installed worker took 11.00 seconds to initialize Pianoverse. Dispatch returned in 139 microseconds, the view opened after 18.14 seconds and the host remained available after closing the view. These are individual observations under varying load. No sound, playback, real state recovery, other plug-ins or full desktop workflow were tested.
