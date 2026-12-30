# Separate draft discard from engine shutdown

English | [中文](d7b71ee9-8615-441b-81bc-331f3bf65aea-discard-workspace-blockers.zh.md)

The close dialog returned a generic busy error after **Discard my draft**. The [shutdown check](../../engine/src/session/managed_desktop.rs) also blocks on idle MIDI connections and catalog discovery. Neither operation writes the draft. The recording did not identify which condition was active.

[Discard](../../engine/src/session/drafts.rs) now keeps the checks for active work and returns the first concrete reason. Idle ports and catalog discovery can continue. The shutdown and idle checks retain their original rules. In a shared workspace the close dialog uses `only_mine`. At execution the engine checks revision, management rights, other connections, pending authors and retained history again.

The targeted checks passed, including external changes without an authenticated author and the transition from a pending export to a finished one. The [export fixture](../../engine/src/session/managed_desktop.rs) supplies the format, bit depth and tail length required by the job schema so the test reaches the discard check.

The [in-memory port test](../../engine/src/session/midi_ports/tests.rs) distinguishes idle connections from reserved notes. The [simulated desktop tests](../../engine/src/session/drafts/tests/close.rs) cover a blocked discard, retry, a second writer joining and edits left after disconnect. The original code hid the reserved-note reason. No physical MIDI port or playback was used. See also [close feedback](2fadb2fd-018e-4b19-97ee-21f03fc4ada3-close-feedback.md).
