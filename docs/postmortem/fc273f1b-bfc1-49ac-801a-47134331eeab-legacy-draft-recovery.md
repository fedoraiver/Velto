# Closing a window leaves a package that cannot reopen

English | [中文](fc273f1b-bfc1-49ac-801a-47134331eeab-legacy-draft-recovery.zh.md)

## Symptom and cause

After **Close without saving**, the next launch could fail with `Uncommitted or changed workspace entry 'project.velto'`. Closing the viewport left applied edits in the shared working tree. A legacy owner marker proves a directory and path but cannot establish the saved contents or the editor's identity.

## Correction

The new requirement separates commit, keep, discard and cancel in the [close dialog](../../ui/src/titlebar/close.rs). [Recovery](../../engine/src/session/drafts/recovery.rs) offers the verified owner an isolated draft or the saved version and preserves the old tree. On Windows, reopening a directory handle for rename failed with error 5. The [move](../../engine/src/package_workspace/recovery/isolate.rs) now releases the inner lease, opens a rename handle and rechecks identity against the pinned directory before proceeding.

## Verification and limits

`preserve_moves_the_complete_home_once_without_publishing` and `legacy_recovery_needs_the_verified_owner_and_never_gains_publication_rights` passed on Windows with temporary packages. The second test keeps and reopens the recovered draft and verifies that it cannot overwrite the original. No user workspace was opened.

## An interrupted Mac workspace has broad permissions

An older checkout can leave a directory with mode `0755` and an owner file with mode `0644`. The [private workspace check](../../engine/src/package_workspace.rs) refuses these entries before recovery can establish ownership. The diagnostic now explains how to preserve the entire directory. Never repair permissions automatically or publish from it. The temporary regression `macos_legacy_permissions_leave_the_workspace_and_package_untouched` passed and verified the original bytes and permissions. No real recovery was attempted.
