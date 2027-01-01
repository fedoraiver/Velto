# Recording permission disappears after changing projects

English | [中文](fc6fd617-f34d-4be7-85f8-f69dcb564813-recording-grant-project-switch.zh.md)

## Symptom and cause

After switching projects, a session started with the engine's `--allow-audio-recording` flag kept monitoring but lost recording. Rebuilding the device status copied only the input grant.

## Correction

In `6cdc120c`, the [file commands](../../engine/src/files.rs) preserved both grants when replacing a project within the session. They did not copy an armed track, capture stream or pending take. [Startup](../../engine/src/main.rs) applies the flags to the originating session. A separate project session inherits neither grant. The engine checks extra access for a verified desktop [on each request](../../engine/src/session.rs).

## Regression and limits

`explicit_device_grants_survive_a_project_switch_without_arming` first checked input-only access, then enabled recording, switched projects and checked that both grants remained. The fake backend opened no devices. In `eb227762`, the [device tests](../../engine/src/session/devices/tests.rs) switched to separate package sessions. `explicit_device_grants_stay_in_the_originating_session_without_arming` checks that the original session retains both grants, the other session cannot arm input and neither session starts a take. Drivers remain untested.
