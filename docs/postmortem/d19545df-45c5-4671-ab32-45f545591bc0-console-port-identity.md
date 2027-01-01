# A changed port ID could turn a console into a performance input

English | [中文](d19545df-45c5-4671-ab32-45f545591bc0-console-port-identity.zh.md)

## Trigger and cause

A disconnected console retained its two IDs. When a driver assigned a different ID to the same input name, the desktop could restore a saved performance route or recognize the replacement as a keyboard. The pair exclusion used IDs while automatic discovery used names. Control messages could then reach tracks.

## Fix and checks

Keep the confirmed input name in the [pair snapshot](../../protocol/src/midi_ports.rs) until explicit release. [Discovery](../../ui/src/midi_ports/discovery.rs) skips the reserved ID and name. [The engine](../../engine/src/session/midi_ports/mod.rs) repeats the name check against a fresh scan. Manual connections still use exact IDs.

[The engine check](../../engine/src/session/midi_ports/console/tests.rs) `console_loss_blocks_automatic_input_with_the_same_name_and_a_new_id` distinguishes manual selection from automatic recovery. [The desktop check](../../ui/src/midi_ports/discovery/tests.rs) `console_reservation_blocks_saved_and_first_use_by_name_until_released` covers both automatic paths. Both isolated checks passed. Static inspection found the reservation on both sides. Physical hot-plug and driver renaming remain unverified. In [headless picker tests](../../ui/src/devices/console/tests.rs), [clear unused texture updates](d5ed8b76-f915-46fb-bac9-c7a95e116eb4-headless-texture-delta.md) before inspecting the frame. Both picker checks and both [inspector checks](../../ui/src/midi_chain/tests.rs) passed after this cleanup. See also [console traffic during Stop](90b0ebbc-6041-4158-9e87-e5b6102578ae-console-stop-drain.md).
