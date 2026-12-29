# The first keyboard event breaks an older desktop connection

English | [中文](21a08a77-e0b7-478e-9896-812b03a4fc02-midi-extension-old-desktop-pipe.zh.md)

## Symptom and cause

Both versions issue a socket challenge. Sending `MidiConnected` immediately makes an older reader reject the unknown frame and close the shared control pipe, also dropping the main window’s identity.

## Correction

[Keyboard output](../../ui/src/keyboard/output.rs) probes `status` on its own socket first. Only `desktop_midi: false` requests identification. Poll the read-only status while the pipe catches up. Never replay a note or recording request.

## Regression and limits

`desktop_midi_probes_before_writing_a_new_pipe_frame` simulates missing, malformed and already-confirmed fields, then a delayed handshake. No old executable or MIDI port is required.
