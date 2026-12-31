# A direct save on macOS required the Windows draft store

English | [中文](9f658bb2-da5e-4863-8a26-8a75d9423e2b-macos-direct-history.zh.md)

## Symptom and cause

After [the engine built on Apple Silicon](0a49b5de-aab2-4041-abcc-dd8d8a364008-portable-snapshot-tags.md), a direct session could edit, undo and redo. Saving the changed package returned `denied` with `Cannot verify the private draft store.` [Git history](../../engine/src/session/versions.rs) used the [managed draft store](../../engine/src/session/draft_store/platform.rs) to locate its repository. The production implementation refused this request outside Windows x64. Unit tests supplied a temporary root and missed the failure.

## Fix

For direct sessions on macOS, [resolve local history](../../engine/src/session/versions/macos.rs) under `$HOME/Library/Application Support/Velto/Versions`. Check directory ownership and permissions, open each child without following links and create missing directories with mode `0700`. Keep the existing package and project ID scope, [Git publication order](../../engine/src/session/managed.rs) and managed draft protection. If the directory cannot be verified, saving fails before replacing the package.

## Checks and limits

The [production engine test](../../engine/tests/macos_direct.rs) confirmed that a redirected history path left the package unchanged. After removing the link, the same revision saved successfully and reopened with the same Git head. The directory tests also rejected a parent writable by other users. On Apple Silicon, a native GUI connected by port reported each edited, undone and redone revision through `get_context`. Saves with and without a preexisting project ID preserved comments and CRLF. These checks used isolated home directories. They did not exercise managed sessions, devices, plug-ins or other operating systems.
