# Keep a draft from the starter project without publishing it

English | [中文](5523598c-e7cd-4dc6-88e5-8d74109127e5-temporary-package-draft.zh.md)

The factory Sketch starts with `velto 1`. After an edit, **Keep my draft** failed because the journal required a saved project ID. The close prompt stayed open. The actor vault deliberately gives each opening a different identity, so reusing the transient ID would not restore the draft.

The local shared journal now uses the canonical path, file identity and verified package digest when the saved header has no ID. [Package storage](../../engine/src/package_workspace/storage.rs) derives a local key. [Journal loading and saving](../../engine/src/session/drafts/journal.rs) keep this scope separate from project IDs, independent workspaces and credentials. The engine verifies the original before confirming retention. An independent workspace still needs a saved ID to resume.

If another workspace saves first, the engine checkpoints the pending shared edits against the new file identity and keeps their original merge base. An uncommitted **Save project ID** follows the new opening's temporary ID in both draft text and undo history. Both temporary-package checks passed, including keeping after undo and redoing after reopening.

The [temporary package regression](../../engine/src/session/drafts/tests/close.rs) uses a copy of Sketch and a simulated desktop. It checks unchanged package bytes, reopening, rejection of a previous credential, a byte-identical replacement and discard followed by another reopen. The original code rejected the keep request. Real user files and Windows credential storage were left untouched. See also [discard protection](d7b71ee9-8615-441b-81bc-331f3bf65aea-discard-workspace-blockers.md).
