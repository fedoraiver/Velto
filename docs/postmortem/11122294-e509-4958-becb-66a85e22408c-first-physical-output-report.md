# The first playback reply omitted active bus outputs

English | [中文](11122294-e509-4958-becb-66a85e22408c-first-physical-output-report.zh.md)

## Symptom and cause

With a saved [physical bus assignment](../physical-routing.md) and a closed output, the first successful `play` reply could omit `status.devices.active_bus_outputs`. A subsequent device poll could show the expected send. Reading the saved assignments would also include inactive sends and other projects.

The [output acquisition path](../../engine/src/session/realtime.rs) copied the stream report before the [audio engine](../../engine/src/audio.rs) prepared and published the sends. The [transport update](../../engine/src/audio/transport.rs) copied only the warning on success. The [command handler](../../engine/src/session.rs) then serialized that incomplete state.

## Fix and verification

Report the stream, active sends and warning together immediately after successful publication. Both transport updates and [live output setup](../../engine/src/session/midi_input.rs) use `report_published_plan`. A replacement with no sends clears the previous report. [Device teardown](../../engine/src/session/devices.rs) clears active sends while retaining the saved selection.

The [first reply regression](../../engine/src/audio/devices/tests.rs) seeds the published control state with one active send and settings for two projects. It checks the serialized status before any poll, then supplies an empty list for the next plan. The [duplex loss regression](../../engine/src/session/devices.rs) checks that both errors survive, active routes clear and input requires a new authorized request.

Both `physical_first_reply_reports_the_published_plan_without_a_device_poll` and `physical_duplex_loss_clears_active_routes_and_requires_authorized_rearm` passed on macOS arm64. Static inspection confirmed that both publication paths update the report before returning. Live playback, driver timing and hardware disconnection remain unverified.

The engine checks [desktop recording permissions](5edb8127-c127-4145-ae89-df28cf225d9f-desktop-audio-permissions.md) separately when preparing outgoing snapshots.
