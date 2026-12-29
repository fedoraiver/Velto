# 034 · Adding B cancels the pending editor for A

English | [中文](034-second-placement-cancels-first.zh.md)

## Symptoms and reproduction

Add two devices in succession before the first worker is ready. A blanket revision check discarded the first job when the second local edit committed.

## Cause and fix

Only a matching local placement reply for the immediate next revision can advance earlier intents. Drop old read tickets and revalidate file, project and complete device identity in the next snapshot. Keep undo, deletion, disconnect and project changes as cancellation boundaries.

## Checks and limits

`two_local_adds_each_start_and_open_once_across_a_revision_change` simulates two starts and two opens, one per device, while ignoring a delayed reply. The test checks protocol order. It does not establish real startup timing.

Source · [tests.rs](../../ui/src/plugin_launch/tests.rs) · `9903ead`

Related cases · [029](029-effect-group-shift.md) · [033](033-editor-busy-error.md)
