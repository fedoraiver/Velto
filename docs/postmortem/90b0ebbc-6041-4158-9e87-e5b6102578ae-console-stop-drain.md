# Stopping a MIDI take could dispatch a console edit inside the drain

English | [中文](90b0ebbc-6041-4158-9e87-e5b6102578ae-console-stop-drain.zh.md)

## Trigger and cause

A console switch could be ahead of the last performance packet on a different port. A disconnected take could also refer to an ID now used by a console. Draining the wrong packet could run `SetTrack` inside Stop. [Installing the edit](../../engine/src/session.rs) clears recordings, so unconditional removal of the expected take could panic. A port ID alone cannot identify the original stream.

## Fix and checks

[The shared merge](../../engine/src/session/midi_ports/mod.rs) retains its arrival cutoff, stream check, per-input FIFO and bounded budget. Stop excludes console input and feedback. The ordinary poll handles those packets later. [Stop](../../engine/src/session/recording.rs) checks the take, current grant, revision, project and stream again after draining. A missing or invalid take cannot publish a replacement. [Delayed access](../../engine/src/session/participants/local.rs) requires the original desktop authority in a managed session.

[The queue check](../../engine/src/session/midi_ports/console/tests.rs) `console_stop_merge_defers_an_earlier_switch_and_rejects_a_reused_id` checks the event cursor, retained switch and separate undo step. The isolated queue check passed. Static inspection confirms no console dispatch inside the Stop merge. [The full recording regression](../../engine/src/session/midi_ports/tests.rs) `console_does_not_reenter_recording_stop_on_the_same_or_a_different_input` covers both roles. This review did not run it. No devices or recording sessions were exercised. See [queued selection](6ad4d2eb-7595-4198-bc8f-c6a9db094e8e-midi-queued-selection.md) and [reconnecting by input name](d19545df-45c5-4671-ab32-45f545591bc0-console-port-identity.md).
