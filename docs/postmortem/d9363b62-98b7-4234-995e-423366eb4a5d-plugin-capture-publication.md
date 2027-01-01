# A plug-in checkpoint advances before the project write succeeds

English | [中文](d9363b62-98b7-4234-995e-423366eb4a5d-plugin-capture-publication.zh.md)

## Symptom and cause

After a plug-in edit, block replacement of the working copy. The project still points to the old state, but the worker used to accept the candidate during capture. A retry could then compare the live sound with an edit the project never recorded. A failed read could also stop a healthy group.

## Correction

The [worker](../../engine/src/plugins/host/worker.rs) keeps the candidate separate from its confirmed reference. The [host](../../engine/src/plugins/host/state.rs) checks the generation, instance, previous reference and captured bytes. When the candidate matches the proposed project, the engine skips restoring it over the live edit.

The [session](../../engine/src/session.rs) confirms the capture only after replacing the working copy. A rejected edit or failed write cancels the candidate. Staged resources may remain unreferenced. A lost acknowledgement after publication retires the group with the new checkpoint. The [control channel](../../engine/src/plugins/host/ipc.rs) rechecks processor health after a read error. A transient error leaves a healthy worker available for another attempt.

## Verification and limits

On Windows x64 the [silent session tests](../../engine/src/session/plugin_host/state_tests.rs) cover a blocked replacement, rejected authorization, retry, undo and redo. The package test saves and reopens a temporary project, compares both streams and checks that opening the package did not start a worker. The [host tests](../../engine/src/plugins/host/tests.rs) cover a lost confirmation. All 78 selected engine tests passed with one test thread and again with four. Real plug-ins, audio output and macOS remain unverified.

Related cases · [An unchanged snapshot is corrupt](9183e76e-5cd8-44d6-bc15-1adf073ee6c9-unchanged-plugin-snapshot.md) · [A failed group loses its original error](e9b11688-dee3-480d-b751-c4c21a8f241e-worker-failure-cause.md)
