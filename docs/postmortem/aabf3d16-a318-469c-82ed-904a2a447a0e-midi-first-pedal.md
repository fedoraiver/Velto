# The first MIDI plan could lift a held sustain pedal

English | [中文](aabf3d16-a318-469c-82ed-904a2a447a0e-midi-first-pedal.zh.md)

## Trigger and cause

Press CC64 before the first stream opens on a track with an enabled MIDI processor. [Opening the output](../../engine/src/session/realtime.rs) can attach pending controls before the first plan. [Live note input](../../engine/src/session/midi_input.rs) can install the plan first. When controls arrived first, comparing the initial plan with an empty map misclassified initialization as an edit. [Input reconciliation](../../engine/src/audio/live/input.rs) then released the pedal and the next note ended at key-up.

## Fix and checks

[The live map](../../engine/src/audio/midi_chain.rs) checks for a previous project before reporting a chain change. Subsequent changes to the enabled processors still release that track's sustained notes and pedal. Project replacement clears all old holds.

[The queue regression](../../engine/src/audio/midi_chain/live_tests.rs) `midi_chain_first_plan_keeps_the_pedal_in_both_attach_orders` checks transposition, key-up with the pedal down and final release in both orders. The isolated queue regression passed in both orders. Static inspection confirms the two paths converge on the same mapping. Device startup and audible sustain remain unverified. See also [matching cancellation to the queued slot](1fbe6876-a88e-4094-80e7-070561ad9c27-midi-queue-slot-test.md).
