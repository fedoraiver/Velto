# Adding B cancels the pending editor for A

English | [中文](779f680f-605c-40d8-9bfa-1766abf6a37a-second-placement-cancels-first.zh.md)

## Symptoms and reproduction

Add two devices in succession before the first worker is ready. A blanket revision check discarded the first job when the second local edit committed.

## Cause and fix

Only a matching local placement reply for the next revision can carry earlier launch requests forward. Drop old read tickets and revalidate file, project and complete device identity in the next snapshot. Keep undo, deletion, disconnect and project changes as cancellation boundaries.

## Checks and limits

`two_local_adds_each_start_and_open_once_across_a_revision_change` simulates two starts and two opens, one per device, while ignoring a delayed reply. The test checks protocol order. It does not establish real startup timing.

Source · [tests.rs](../../ui/src/plugin_launch/tests.rs) · `9903ead`

Related cases · [Inserting the first instrument retires running effects](e88da53d-e49d-468f-b0ba-9fbc063484aa-effect-group-shift.md) · [An editor busy reply is labeled as unsupported](8425004e-ce1d-4944-ac5a-c48b7f375f2e-editor-busy-error.md)
