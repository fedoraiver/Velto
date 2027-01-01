# A queued MIDI packet can outlive its original permission

English | [中文](75a4225d-f919-4169-b17d-437f001348e1-retrospective-stream-owner.zh.md)

## Trigger and cause

A driver can enqueue a note during input open. The owner can then disconnect, lose access or change request source before the first poll. Assigning an owner when the first packet is read would let a later permission grant recover older input. Assigning the stream's start time after opening could also drop a legitimate first note.

## Fix

[The port manager](../../engine/src/session/midi_ports/mod.rs) reserves the stream number and binds the direct caller before opening the input. A failed open removes that binding. [The private buffer](../../engine/src/session/retrospective.rs) checks the actual port and stream, connection, source and verified desktop identity. Revocation or loss drops the binding. Reinstating a grant does not attach old data to a new owner. Clear, disable and project changes fence out packets that arrived before the reset.

## Checks and limits

[The memory regression](../../engine/src/session/retrospective/tests.rs) `retrospective_clear_disable_and_identity_changes_fence_pending_packets` covers stale input, disable and source changes. The macOS integration run passed this test and the passive settings and authorization check `retrospective_private_commands_reject_delegation_and_persist_settings`. Windows results were pending at review. Static inspection confirmed that the port is bound before the driver call. [The connection regression](../../engine/src/session/retrospective/ports.rs) `retrospective_unpolled_input_does_not_survive_revocation_or_connection_loss` requires the system lease even with the test driver and was excluded from execution. Hardware arrival during open remains unverified.

See [how recovery checks the pending queue](bdff8745-1209-43fb-b760-835de26438a5-retrospective-pending-input.md) and [how a console reserves an input name](d19545df-45c5-4671-ab32-45f545591bc0-console-port-identity.md).
