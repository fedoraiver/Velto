# A queued MIDI press follows a later track selection

English | [中文](6ad4d2eb-7595-4198-bc8f-c6a9db094e8e-midi-queued-selection.zh.md)

## Symptoms and reproduction

Queue a note-on addressed to `selected_track`, select another track before polling, then release the key. Also try two fast selection changes before draining the input queue.

## Cause and fix

Resolving the track only while draining the queue can apply a newer selection to an older press. Mark selection boundaries in the input stream after restoring desktop context, including after automation and external edits. Resolve each press against its interval and retain the target through release. Automatic discovery and reconnect were separate feature requests.

## Checks and limits

Use `queued_presses_keep_each_selection_and_release_the_original_targets` and `reconnect_discards_queued_packets_pedal_holds_and_duplicate_attacks` with the in-memory driver. These cover event ownership and cleanup. No hardware timing, live sound or driver reconnect was measured.

Source · [mod.rs](../../engine/src/session/midi_ports/mod.rs) · [session.rs](../../engine/src/session.rs) · `8d0943a`
