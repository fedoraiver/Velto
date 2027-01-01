# Windows refuses to replace the open package

English | [中文](7d5bb5fb-a2ff-4fa4-9160-ab62d93427c5-package-replacement-handle.zh.md)

## Symptom and cause

Two workspace checks failed with access denied. The original version kept its read handle alive across publication. Windows could reject the rename even after a successful content comparison.

## Correction

[Workspace storage](../../engine/src/package_workspace/storage.rs) records volume, file identity and creation time on Windows. Reopen to verify identity and bytes and release the handle before publication. Keep the workspace lease and reject same-byte replacements.

## Regression and limits

Both previously failing `package_workspace::tests` passed after `c9ce9f7`, including replacement with identical bytes and an in-place change. These checks use temporary local files. Network shares remain untested.

## Exclusive package creation

The package-only creation flow exposed a second handle lifetime issue. Windows reported sharing violation 32 on the first open. The engine had kept the writer open after publication to prove exclusive creation. The reader denies write sharing. In `c17bd2c`, [creation_receipt](../../engine/src/package_workspace/storage.rs) opens a read-only handle while the writer is still alive, compares their file identities and checks the published path. The writer drops before extraction. Keep the read-only proof until the engine has verified the new project and any one-time Owner claim.

`creator_claim_is_private_once_and_survives_a_package_reopen` and `moving_another_package_over_a_new_path_invalidates_the_creation_receipt` passed with real temporary files and in-memory Actor records. The `owner` marker is locked while the workspace lives. `denied_visibility_change_preserves_edits_and_recovery_marker` reads it only after releasing that lease. The production registry was not exercised.
