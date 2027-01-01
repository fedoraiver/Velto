# Link warnings could outlive a repair

English | [中文](111d94da-5a2f-4f7c-a446-3ee2b7624378-relink-link-diagnostics.zh.md)

## Trigger and cause

The package stored an initial link restoration failure together with other errors. Repair and undo changed the manifest or temporary links without updating that warning. Clearing the combined message would also hide an unrelated package error.

## Correction

[Package snapshots](../../engine/src/session/managed.rs) combine an independent link diagnostic with other errors. [The diagnostic check](../../engine/src/session/media/relink/publication.rs) validates the manifest, transient links and authorized paths after a batch link repair or a local checkout change. Undoing or redoing a repair also runs the check. It never creates skipped links or reads unselected file contents.

## Verification and limits

[The shared-member regression](../../engine/src/session/media/relink/tests.rs) adds an unrelated package warning, repairs the link, then undoes it. It checks that only the link warning disappears and returns. The regression passed on macOS arm64. Native error presentation and external changes after the check remain untested.
