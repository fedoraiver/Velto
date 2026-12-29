# The first keyboard event breaks an older desktop connection

English | [中文](21a08a77-e0b7-478e-9896-812b03a4fc02-midi-extension-old-desktop-pipe.zh.md)

## Symptom and cause

Both versions issue a socket challenge. Sending `MidiConnected` immediately makes an older reader reject the unknown frame and close the shared control pipe, also dropping the main window’s identity.

## Correction

[Keyboard output](../../ui/src/keyboard/output.rs) probes `status` on its own socket first. Only `desktop_midi: false` requests identification. Poll the read-only status while the pipe catches up. Never replay a note or recording request.

## Regression and limits

`desktop_midi_probes_before_writing_a_new_pipe_frame` simulates missing, malformed and already-confirmed fields, then a delayed handshake. No old executable or MIDI port is required.

## Follow-up after removal of the compatibility probe

`59ead2c` removed the preflight check for older engines. On receiving a challenge, [keyboard output](../../ui/src/keyboard/output.rs) first sends [`MidiConnected`](../../ui/src/plugins/editor_keys.rs) over the private pipe. If the write fails, it skips the status check. After a successful write, it polls read-only `status` on the keyboard socket while `desktop_midi` is false, with a 50 ms retry window. It never retries a note or recording command during identification.

The replacement test `desktop_midi_checks_status_only_after_sending_the_challenge` simulates a failed send and a successful send followed by `false` then `true`. It checks the order of operations without testing compatibility with older engines.
