# Changing a MIDI route could retain a failed output

English | [中文](0a347fd9-cdc7-4438-ae8f-09279c4cda27-midi-reroute-release.zh.md)

## Symptoms and reproduction

Hold a note on output A. Add output B to the input's route while keeping A. If sending the release to A failed, the engine could still reopen the input with a route to the closed output.

## Cause and fix

[Route validation](../../engine/src/session/midi_ports/mod.rs) ran before the engine closed the old input. Releasing its notes could close a failed output after validation. The engine now rechecks every requested MIDI output after cleanup and before opening a replacement stream. If a required output has closed, `connect_midi_port` returns `invalid` and the input stays disconnected. Reconnect the output or omit it when reconnecting the input.

## Checks and limits

Before the fix, the response lacked the expected `invalid` code. The [in-memory regression](../../engine/src/session/midi_ports/tests/timing.rs) `rerouting_rechecks_outputs_after_a_failed_release` passed on Windows. It checks that A and the input stay closed and that reconnecting to B alone forwards the next note. Recovery on hardware remains unverified.

[Ordering across MIDI inputs](704aa409-7359-4e9f-b06c-40f6a9684991-midi-input-merge.md) covers shared note ownership while routes remain connected.
