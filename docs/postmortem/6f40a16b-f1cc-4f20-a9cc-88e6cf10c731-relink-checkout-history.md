# A rebuilt checkout could block undo after repairing a link

English | [中文](6f40a16b-f1cc-4f20-a9cc-88e6cf10c731-relink-checkout-history.zh.md)

## Trigger and cause

A managed save or synchronization can replace the working copy while preserving its undo and redo stacks. A link edit keeps the project text unchanged. The private repair record still pointed at the previous directory, so undo rejected the top step and left earlier text changes unreachable. A new checkout can contain the same manifest without the temporary symlinks.

## Correction

[Installing history](../../engine/src/session/drafts/journal.rs) reconciles both stacks with the session's private records. [Link publication](../../engine/src/session/media/relink/publication.rs) matches the step ID, actor, operation, targets, name and equal source. Rebinding requires the same package and project, current authority, verified inventory, exact manifest bytes, original content and expected transient link state. The engine removes any step it cannot verify from both the stack and the private map. Portable history excludes link repairs. See [media ownership in managed drafts](90ddeed3-a119-4e3d-a1c2-d0ebb4fbb471-draft-media-members.md).

## Verification and limits

[The checkout regression](../../engine/src/session/media/relink/tests.rs) replaces the temporary project directory with an unproven copy and exercises each stack. It checks that the preceding text edit remains undoable. The same-source regression checks exact undo, redo and a substituted candidate. In a temporary package, `batch_relink_verified_checkout_requires_manifest_content_and_transient_link` restores undo and redo on a verified fork. A missing transient link, a different manifest or changed candidate bytes each remove the repair. Neither the outer package nor the candidate changes during migration. The checks passed on macOS arm64. Saving through a live managed session remains untested.
