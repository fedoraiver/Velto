# Dissolving a VCA removed unrelated network metadata

English | [中文](dbf5354b-1d28-48cf-beaa-77d2b5c625ff-vca-network-marker.zh.md)

## Trigger and cause

A project-level `# velto-network` line can occur between VCA statements. Deleting every nonempty code line from the VCA header through its terminator also deleted this independent declaration. It carries routing identity even when it looks like a comment.

## Correction

[The VCA editor](../../engine/src/edit/vca.rs) now removes only the header, member and point statements, and the terminator. It leaves intervening bytes in place. [Managed history](../../engine/src/session/changes/rows.rs) identifies the VCA by its ID, members by track ID and points by parameter and point ID. Unknown statements retain the existing conservative handling.

## Verification

[The network editing regression](../../engine/src/edit/network/tests.rs) interleaves an indented declaration with trailing spaces and CRLF, checks the full text and decoded network after deletion, then compares the entire file after undo. [Managed edit checks](../../engine/src/session/changes/tests.rs) cover separate row replay and stale conflicts. The managed index for network declarations belongs to the network integration. These checks do not exercise hosted processing.

Both Windows checks passed. The synthetic file matched byte for byte after undo, and a stale edit conflicted without overwriting a later gain change.
