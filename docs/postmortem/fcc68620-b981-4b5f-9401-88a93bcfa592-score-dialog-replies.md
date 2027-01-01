# Late score replies reached a reopened dialog

English | [中文](fcc68620-b981-4b5f-9401-88a93bcfa592-score-dialog-replies.zh.md)

## Requirement and failure

Saving a print file prepares HTML. The user decides whether to open it. Closing a waiting dialog does not cancel work already sent to the engine.

If a user requested one part, closed the dialog and requested another part at the same revision and path, the first success could enable **Open print file** for the second part. The second write would then fail because the file existed. The dialog had already stopped waiting and ignored that failure.

## Cause and fix

The operation, path and revision can repeat across requests. The [exchange dialog](../../ui/src/score/exchange.rs) stages the exact command with the [desktop preview queue](../../ui/src/preview.rs). [Studio](../../ui/src/main.rs) binds the winning dispatch ticket to that dialog and routes replies and enqueue failures by ticket. Reopening creates a fresh dialog. A different ticket cannot complete or fail its request, even if all paths and revisions match.

The desktop draws the modal separately from the panel body. [Shortcut handling](../../ui/src/workbench.rs) suspends workspace shortcuts while it is open. Losing the connection discards the dialog.

## Verification

The [ticket test](../../ui/src/score/exchange.rs) simulates a late success and failure, a failed second write, cancellation before send and a successful retry. [Headless input tests](../../ui/src/score/tests.rs) cover modal shortcuts, cancellation and preserving the original Windows path. Native file selection, browser handoff and printing remain unverified.

Related records cover [selection on a rejected send](c8bd3142-34e2-4af0-832d-c6de1b60a90d-session-view-selection.md) and [undo capacity during MusicXML import](517d93e9-a5d0-4fe0-8bdc-da203742c314-musicxml-undo-budget.md).

The modal shortcut test also encountered [unhandled texture updates in headless tests](d5ed8b76-f915-46fb-bac9-c7a95e116eb4-headless-texture-delta.md). The [dialog ID trait bound](7735c8bd-e998-4f30-8df7-4ba3f02dc90a-score-modal-id.md) affected compilation separately.

Both score protocol checks and five of the six desktop checks passed on the first Windows run. Once the fixture cleared unused texture updates, all six desktop checks passed individually, including the original shortcut assertions for the three dialogs.
