# Independent copies could not read media in a managed draft

English | [中文](90ddeed3-a119-4e3d-a1c2-d0ebb4fbb471-draft-media-members.zh.md)

## Trigger and symptoms

Open a package with copied media in a managed session. Edit the draft so that one embedded file is still in use and another is referenced only by a retained resource version. A `pack_project` preview could fail to read either file even though the package already contained both. Granting access to the original media folder did not authorize the draft directory.

## Cause

The engine granted access to the shared media directory at startup. The desktop then worked in a separate checkout. The [collector](../../engine/src/session/collect.rs) used the workspace reader for generated files such as freezes, but looked up ordinary copied files through external media permissions. Their relative `Media/` paths now resolved under a different root. Granting the whole temporary directory would also expose unlisted files.

## Correction

[Media reads](../../engine/src/session/collect/links.rs) distinguish linked originals from embedded members. The [workspace reader](../../engine/src/package_workspace/freeze.rs) requires an indexed path, locates the member in the draft or its shared base, and checks the workspace, directory and fingerprint. Collection preserves each embedded path across current and retained references. External links still require authorization and a matching link manifest. Velto refuses links to temporary package media.

[Package creation](../../engine/src/session/pack.rs) checks resource ownership before preview and again before publishing the output. Confirmation must match the reviewed inputs and destination. The writer rechecks the source, resource manifest and destination, then creates the new file without overwriting an existing one. Even if the original has moved, its old path remains ineligible.

## Changed requirement

[Save As and Save a copy](../project-packages.md) both package the current workspace under a fresh project ID. Stored plug-in state, retained versions and protection flags travel with the project. The new package omits the original workspace’s undo and redo history. Only **Save As…** requests a separate window after creation. A failed or unconfirmed switch leaves the original window on the original project.

## Verification and limits

Static review confirmed the following assertions in the [package tests](../../engine/src/session/pack/tests.rs).

- `managed_copy_forks_the_draft_and_its_checkpoints_without_workspace_history` checks the two media paths and bytes, rejects a corrupted state blob, and reopens the copy with a new ID and empty history. It compares the original file, draft, resource index and both history stacks before and after copying.
- `managed_copy_rejects_unlisted_and_replaced_members_and_a_vacated_original_path` rejects an unlisted read, a member changed after preview and a request to recreate the original path. It allows a different destination after the move.

Both tests passed on Windows using synthetic bytes. Actual media playback, desktop activation and the contents of any live project remain unverified. See also [resource manifest changes during ID persistence](9913a464-98b6-41e0-878f-526a7a60c2a9-resource-manifest-identity.md) and [links to temporary package media](fd571e7c-b1f0-4f6a-9094-e4b66bd9fdee-package-link-to-temporary-source.md).
