# VST3 restart notifications hid the reason for a failed instance

English | [中文](f4691ae3-ee02-4a8f-b1f3-245f0a7a069f-vst3-restart-reasons.zh.md)

## Symptom and cause

The worker could report `VST3 configuration changed or status failed. Restart the chain.` after an editor action. In `e3d53fb4`, the [native handler](../../engine/src/plugins/host/native/bridge.cpp) used one invalid bit for a title notification, a timing or layout change, a rejected gesture, a thread violation and a full queue. Startup also cleared that bit during setup. The [Rust binding](../../engine/src/plugins/host/native.rs) mapped native errors, exceptions and excess shortcut matches to the same message. The report alone cannot identify what happened in Pianoverse. A [slow editor opening](5d57643b-0145-4279-8e64-e39b873bccb8-slow-plugin-editor.md) has a separate failure path.

## Recovery boundary

The [ABI 7 bridge](../../engine/src/plugins/host/native/bridge.h) accumulated the original restart bits and retained the first callback fault per instance. A status poll leaves shortcuts untouched. The [control policy](../../engine/src/plugins/host/native/status.rs) refreshes titles by stable parameter ID, preserving startup values and rejecting changed capabilities. A reload, remapped IDs or unknown flags require an explicit recovery decision.

For timing, I/O or routing notifications, the processing thread stops processing before taking another packet. Under the same worker gate, the controller owner verifies latency and tail in frames, bus counts and arrangements. It renegotiates the original stereo buses and activation masks on I/O requests and compares routing destinations on the connected inputs. An explicit routing change without verifiable destinations fails. A synchronous notification during negotiation gets one bounded follow-up. An incompatible result stays failed and reports stage, reason, flags and a safe next action. The bridge never restarts a worker.

## Verification and limits

The previous generic message was present before the fix and absent afterward. Targeted Rust formatting, whitespace, PowerShell syntax and static comparisons of the API order, layout declarations and required exports passed. A separate in-memory model covered all 4,096 combinations of the twelve known bits, fault retention, independent instances, a fresh retry and repeated notifications.

The [metadata regressions](../../engine/src/plugins/host/native/status_tests.rs) use the filter `vst3_status_`. The [PE tests](../../engine/src/plugins/host/bridge.rs) and [packaging simulation](../../tools/test_velto_bridge.ps1) reject ABI 6. All eight fake bridge cases, PE checks and packaging simulations on PowerShell 5.1 and 7 passed after integration. The Windows workspace and isolated x64 Release bridge built successfully. A static read of the PE image confirmed all four required exports.

Silent `scoped_status_` tests covered [failure identity and generation](../../engine/src/plugins/host/ipc/tests.rs), optional initial state probes, required readback of saved state, title refreshes and [isolated bilingual feedback](../../ui/src/plugin_launch/tests.rs). A device without optional startup state must still pass its first inspection. Live worker and plug-in interactions, hardware, audio and exports were not tested. The original Pianoverse flags remain unknown.
