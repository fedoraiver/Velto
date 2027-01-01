# MusicXML replacement could discard its own undo step

English | [中文](517d93e9-a5d0-4fe0-8bdc-da203742c314-musicxml-undo-budget.zh.md)

## Requirement and failure

MusicXML import replaces the arrangement and promises one undo step. A valid preview and matching file fingerprint previously allowed the replacement even when runtime history kept zero steps or could not fit the undo entry. The original source was lost from the undo stack immediately after the write.

## Cause and fix

[Session save](../../engine/src/session.rs) records the previous source and edit metadata before [history retention](../../engine/src/session/versions.rs) trims the stacks. A byte limit counts the serialized step, including escaping, actor, revision, operation name and any [inferred targets](../../engine/src/session/changes.rs). Checking the source length alone misses that cost.

[Score exchange](../../engine/src/score.rs) checks runtime capacity during preview and again after rereading the file at confirmation. For a byte limit it builds the prospective entry using a temporary change log and applies the same trimming rule to it. A new edit clears redo and the newest undo step has first claim on the budget. If the step would disappear, the operation fails before saving. Persisted history and Git retention have separate policies.

## Verification

The [synthetic import tests](../../engine/src/score/tests.rs) cover disabled history, zero bytes, a budget equal to the raw source length, confirmation after limits change, and a larger budget followed by undo. They compare the document, status, stacks and working text after rejection. Recovery across a restart and permission changes after a successful import remain unverified.

All nine Windows engine checks passed individually, including the two import cases above, XML round trips, malformed inputs, printable output, [file permissions](../../engine/src/session/participants/tests.rs), [worker and transaction restrictions](../../engine/src/automation/score_tests.rs), action dispatch and export events. They used temporary text and XML, with no live clients or devices.

See also [Late score replies reached a reopened dialog](fcc68620-b981-4b5f-9401-88a93bcfa592-score-dialog-replies.md).
