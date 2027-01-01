# An unreadable port name hides a duplicate MIDI identity

English | [中文](d51aee76-58f5-4dbb-8611-74d974038dce-ambiguous-coremidi-uid.zh.md)

When two endpoints in the same direction shared a UID, ignoring one with an unreadable name made the other appear unique. Collect all readable nonzero UIDs first. Only expose a named, online endpoint after checking ambiguity. Reconnect uses the same check and cannot redirect by name.

[`backend.rs`](../../engine/src/session/midi_ports/backend.rs) · [`coremidi.rs`](../../engine/src/session/midi_ports/backend/coremidi.rs)

`coremidi_unreadable_name_still_makes_the_uid_ambiguous` passed with synthetic endpoints. Hardware reconnection remains unverified.
