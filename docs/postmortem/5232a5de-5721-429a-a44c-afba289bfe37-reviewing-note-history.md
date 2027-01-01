# Submitting a note edit fails the private resource check

English | [中文](5232a5de-5721-429a-a44c-afba289bfe37-reviewing-note-history.zh.md)

## Symptom and cause

A Contributor changed one note's velocity on an authorized track. Submission failed because normal editing retained earlier pattern versions. The original check treated any changed resource file as a private attachment.

## Correction

The [resource pool](../../engine/src/resource_pool/draft.rs) checks for pattern and curve version history without changes to protection, recording identity or unrelated members. The [proposal](../../engine/src/session/draft_proposals.rs) freezes the text difference. Approval reconstructs the necessary versions from the published project and the accepted text. Private files remain outside the proposal.

## Verification and limits

`a_contributor_can_submit_a_note_without_sharing_private_resource_history` failed before the fix and passed after it. It checks the shared note before approval and unpacks the published result. `approving_a_snapshot_preserves_edits_made_after_submission` also passed. Neither test loaded plug-ins.
