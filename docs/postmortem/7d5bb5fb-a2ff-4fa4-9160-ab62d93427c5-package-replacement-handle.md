# Windows refuses to replace the open package

English | [中文](7d5bb5fb-a2ff-4fa4-9160-ab62d93427c5-package-replacement-handle.zh.md)

## Symptom and cause

Two workspace checks failed with access denied. The original version kept its read handle alive across publication. Windows could reject the rename even after a successful content comparison.

## Correction

[Workspace storage](../../engine/src/package_workspace/storage.rs) records volume, file identity and creation time on Windows. Reopen to verify identity and bytes and release the handle before publication. Keep the workspace lease and reject same-byte replacements.

## Regression and limits

Both previously failing `package_workspace::tests` passed after `c9ce9f7`, including replacement with identical bytes and an in-place change. These checks use temporary local files. Network shares remain untested.
