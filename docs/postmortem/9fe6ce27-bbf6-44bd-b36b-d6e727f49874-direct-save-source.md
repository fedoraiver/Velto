# A direct save can publish another editor's text

English | [中文](9fe6ce27-bbf6-44bd-b36b-d6e727f49874-direct-save-source.zh.md)

## Trigger and symptom

Open a package with a persistent project ID. After the session checks the requested revision and source, replace the working text with a valid document that has the same ID and a different title. A save could take the later text into Git and the package while reporting the earlier revision. Restoring the last saved text in the same interval could also make the operation report a clean save.

## Cause and fix

The [direct save](../../engine/src/session/managed.rs) checked the request before collecting the package. Later checks compared the package with the preview, so a change that preceded collection could pass all of them.

The [workspace preview](../../engine/src/package_workspace.rs) now compares the requested source with [text verified against the actual preview member](../../engine/src/package_workspace/draft.rs) before preparing Git history. The comparison removes one leading UTF-8 byte order mark, as the session reader does. Publication checks the complete preview bytes. Each replacement attempt rechecks the working tree, the staged package and the original. The clean branch also rechecks the source before reporting success.

## Verification and limits

The [direct session regression](../../engine/src/session/managed/direct_save_tests.rs) replaces the file synchronously after the entry check, with and without a byte order mark. It checks the later file, package, revision, both history stacks and pending changes, and requires the temporary Git repository to remain absent. The [preview regression](../../engine/src/package_workspace/draft/tests/history.rs) also changes only the byte order mark after preview and tests a successful retry.

Both regressions passed on Apple Silicon with temporary packages and a passive session. They exercise the check before Git preparation and the pre-publication conflict. They do not force a Windows sharing violation or run a live editor.

Related case · [An interrupted resource installation blocks reopening the saved package](d9c1d90a-cb0f-4662-9971-09fdd830f51d-interrupted-package-install.md)
