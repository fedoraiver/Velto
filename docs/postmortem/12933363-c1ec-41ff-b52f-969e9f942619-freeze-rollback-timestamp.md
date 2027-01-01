# Windows leaves a new freeze file behind after a failed package save

English | [中文](12933363-c1ec-41ff-b52f-969e9f942619-freeze-rollback-timestamp.zh.md)

## Trigger and cause

Repeated saves to the same member name in a temporary workspace exposed a rollback failure. The package rejected stale project text or a mismatched resource manifest. Cleanup then reported a file conflict and left the new WAV in `Media`, blocking another attempt at that path.

[Workspace publication](../../engine/src/package_workspace/freeze.rs) originally recorded the temporary file's identity before renaming it. With Windows timestamp tunneling, the new file can inherit the creation time of a recently deleted file with the destination name. The file ID and bytes can still match while the creation time fails verification.

## Correction

In `72cea8a`, `save_freeze` passes the handle returned by `persist_noclobber` and the expected digest to [Version::published](../../engine/src/package_workspace/storage.rs). That handle identifies the file just published even if someone replaces the path. Capture the Windows creation time there. Before removal, recheck the workspace lease, media directory, file identity, creation time and digest. If verification fails, keep the file and report both errors.

## Regression and limits

[freeze_rejects_conflicts_and_rolls_back_only_its_new_member](../../engine/src/package_workspace/tests.rs) reuses one name with stale text, a missing manifest stamp and an incorrect stamp. Each failure must leave the original package unchanged and the new member absent from disk and the workspace inventory. An occupied target and an external package edit must survive. The assertion now prints the save error if cleanup fails.

[package_freeze_rolls_back_text_and_index_on_late_save_conflict](../../engine/src/exports/freeze_tests.rs) simulates a competing package write with and without an existing resource index. It checks that the other writer's bytes survive and the session recovers its previous text, index stamp, revision and history.

Static inspection confirmed that rollback uses the post-rename identity. The tests do not force timestamp tunneling. This review did not confirm a repeat run on Windows.

Related cases · [A frozen track has no prepared media](68547ab5-bba6-458e-9665-5e123cfa0d9c-unprepared-track-freeze.md) · [Windows refuses to replace the open package](7d5bb5fb-a2ff-4fa4-9160-ab62d93427c5-package-replacement-handle.md)

## Repeated saves of the outer package

After a same-byte replacement was rejected and the original file restored, the first save could succeed but the next one reported a package conflict. Both [ordinary saves](../../engine/src/package_workspace.rs) and [draft publication](../../engine/src/package_workspace/draft/publish.rs) kept the creation timestamp taken before the rename. Each now retains a duplicate handle through replacement and uses [the published identity](../../engine/src/package_workspace/storage.rs) with the verified digest. Failure to query the final metadata leaves the stricter staged receipt in place.

The [direct first-save test](../../engine/src/session/drafts/tests/save_identity.rs) reproduced the second-save failure on Windows. After the fix, both clean and edited packages passed the rejection, retry and unchanged-save checks. A real external replacement still fails verification. The test does not force every possible filesystem or power failure.
