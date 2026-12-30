# Saving a project ID blocked both draft recovery and package saves

English | [中文](9913a464-98b6-41e0-878f-526a7a60c2a9-resource-manifest-identity.zh.md)

## Trigger and symptoms

The original package had a `velto 1` header without a persistent ID and a resource pool with retained versions. Applying `persist_project_id` changed the working text. The next draft check reported `A retained draft member was changed or removed.` Undo restored the old header but left two `pool-*.json` files under `.velto-resources/`. The [directory check](../../engine/src/package_workspace/storage.rs) now reported `Uncommitted or changed workspace entry` for the extra manifest.

Automatic recovery updates, `keep_draft` and `save_package` all needed the same [draft entries](../../engine/src/package_workspace/draft.rs). The [journal](../../engine/src/session/drafts/journal.rs) reported “Workspace recovery could not be updated” while publication also failed. A running window could still show edits absent from both the package and the latest recovery record. Keep the session open and preserve the files for diagnosis. Do not delete a manifest to make a check pass or assume the edits are recoverable.

## Why undo did not repair the workspace

The [resource manifest](../../engine/src/resource_pool/manifest.rs) takes its name and owner from `file:project.velto` before persistence and `project:<id>` afterwards. The [package inventory](../../engine/src/package/inventory.rs) selects the manifest for the current header. The draft checker required every baseline path in that selection and also required the physical tree to match it exactly.

After persistence the selection omitted the file-owned manifest even when it still existed on disk. After undo the selection included that manifest again but omitted the project-owned one. Changing the header back could not satisfy both checks.

## Correction

The [workspace](../../engine/src/package_workspace/draft.rs) binds the original package to the ID assigned at opening. During a pending ID edit it distinguishes the files on disk from the members selected for a draft or package. Two manifests may coexist only for that file and that opening’s ID, with matching formats and entries. The engine checks retained versions, protection flags, recording metadata and referenced blobs. It rejects unrelated owners, conflicting histories and damaged members.

[Publication](../../engine/src/package_workspace/draft/publish.rs) transfers the pool to the saved ID even when only the header changes. The published package contains only the selected manifest. If installation fails, rollback checks the files it wrote before restoring earlier contents. A concurrent replacement must survive. An older workspace that cannot adopt the saved ID remains readable for diagnosis, but publication and journal updates stay blocked until the transition succeeds.

## Changed requirement

[Saving the original](../project-packages.md) now persists the opening ID automatically, even on a clean first save. The engine checks the participant’s actual edits before adding the ID. It carries the ID through undo and redo and removes redundant ID-only steps. The explicit operation remains a working edit until publication. The first Git parent still contains the original ID-less package. The [snapshot check](../../engine/src/package_workspace/draft/snapshot.rs) prevents restoring that parent or reverting the commit that first added the ID.

## Verification and limits

Static review traced both failures to the shared inventory check and confirmed the following regression assertions in source.

- The [workspace tests](../../engine/src/package_workspace/draft/tests.rs) in `tests/identity.rs` cover both manifest owners, publication with and without resource edits, failed writes, and rejection of an unknown owner or changed historical blob.
- The [session tests](../../engine/src/session/drafts/tests.rs) in `tests/save_identity.rs` keep and reopen a shared draft before and after undoing persistence. They check protected pattern versions, both history stacks, save grants and the original package bytes on rejection.

These tests passed with isolated packages on Windows. Recovery of the affected live session remains unverified. Related cases include [keeping a draft without a saved project ID](5523598c-e7cd-4dc6-88e5-8d74109127e5-temporary-package-draft.md) and [reading embedded media for an independent package](90ddeed3-a119-4e3d-a1c2-d0ebb4fbb471-draft-media-members.md).
