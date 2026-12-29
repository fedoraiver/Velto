# Create, open and save project packages

English | [中文](project-packages.zh.md)

Choose **Direct copy** to send someone a single `.veltopack` with its media. Choose **Symbolic links** to keep using the original files on the same machine. **Save current package** writes your edits back to an open package. Use it before sharing the file or closing the session.

## Create a package or folder

1. Open the source project with read access to every media folder it needs, including earlier versions. In the [PowerShell launcher](../tools/Start-Velto.ps1), pass `-MediaDir @('D:\Takes', 'D:\Samples')`. With the engine, repeat `--media-dir` for each folder. Choose only trusted local folders. Save or discard any Source draft.
2. Choose **File → Save copy** and enter an unused name such as `Tour.veltopack` in an existing, writable local folder. For a folder archive, choose **File → Collect project** and enter a new folder name. Relative destinations start beside the current package.
3. Select a media mode and choose **Preview**. Review each source, its path under `Media/` and the total source bytes. Both modes read the originals and include media from unused and protected resource versions. A missing or unauthorized file can block the whole operation. When the private desktop requests access for a direct package copy, check each absolute path before approving. This authorizes only the listed files for this copy. You have two minutes from the first request to finish confirmation. Cancel if any path is unexpected.
4. Choose **Create package** for a project, or **Export portable folder** or **Export folder with links** for an archive. Preview again if the project, resources, media, destination or mode changes. Creation never overwrites an existing destination.

The copy has a fresh project ID. Creation leaves the current project, revision and undo history unchanged. Undo cannot remove the output. Velto opens `.veltopack` files. Keep an archive's `project.velto`, `Media/`, `.velto-resources/` and `.velto-links.json` together when present.

| Mode | What travels with the project | What to authorize when opening |
| --- | --- | --- |
| **Direct copy** (`copy`, default) | Each distinct source path after resolution contributes one byte-for-byte copy. | Velto can read verified package members. External sources still need separate permission. |
| **Symbolic links** (`symlink`) | For external media, a folder contains file links. A package stores only the link manifest for those files. Sharing the manifest reveals the originals' absolute paths, byte counts and SHA-256 fingerprints. | Approve the folders containing the originals. Creating links also requires operating system permission, including during package creation. |

**Embedded media.** Both modes keep the actual bytes for [frozen tracks](guide.md), recorded takes, consolidated clips and files imported with a direct `edit_media` request. This includes retained versions. These copies travel with the package and stay out of **Package media links**. Saving one of these results also saves pending edits.

**Protect the originals.** Velto checks the manifest and reads each original through the session's media permissions. Creating, repairing or cleaning up a managed link leaves the target untouched. An external editor writing through that link can change the original. For independent edits, create a direct copy first. Avoid making links to files inside a temporary package workspace.

## Open and save changes

1. Choose **File → Open project** and select the `.veltopack`. For linked media, enter the trusted folders under **Allowed media folders**, one absolute path per line. Choose **Open or focus**. The manager opens a separate project window or focuses the existing one. The current project stays open.
2. Check **Settings → Project packages** for the package path, mode, errors and unsaved changes. Velto verifies the package and edits a working copy at `Tour.veltopack.workspace/files/project.velto` beside it. Allow space for extraction and a temporary replacement package. On Windows Velto tries to hide each newly created workspace. To locate it for recovery, enable **View → Show → Hidden items** in File Explorer. A hidden directory still takes space. Existing directories keep their attributes.
3. Save any Source draft. Choose **File → Save current package**, verify the path and choose **Save current package** in the dialog. The engine checks the project, workspace and original package before replacing the package atomically. The mode, revision and undo history stay the same. To change modes, create a new package.

Closing a window does not write back edits. A managed session with unsaved package changes stays alive and refuses a close request. Reopen its window from **Settings → Sessions** to save. If you see `permissions_mismatch`, the running session has different media grants. Save first, close its window, disconnect participants and finish outstanding work. Close the session from another window's **Sessions** page, then reopen with the required folders.

Relative destinations for new projects, templates, recovery and exports resolve beside the outer package. For a new source or replacement, use **Browser → Media** with a WAV or AIFF in an authorized directory. Velto checks the bytes and copies them into the package. Keep workspace files under Velto's control. Links into temporary package storage are refused.

## Repair a moved original

1. Open the linked package with access to the new location. Velto checks the originals before rebuilding links. If restoration fails, look for the error under **Settings → Project packages**.
2. Expand **Package media links** and select the affected path, or enter it exactly, for example `Media/0001-voice.wav`. Enter the original's new absolute path and choose **Relink original**.
3. Check for further errors and repeat for other moved files. Choose **File → Save current package** to keep the updated paths.

The replacement must match the recorded length and SHA-256. Repair updates the link and manifest for all placements and retained versions sharing that path. It leaves the project text, revision and undo history unchanged. A different recording requires a media reference edit. Velto refuses to overwrite an unrelated file or an unexpected link. If the system cannot create links but the recorded originals remain authorized and intact, you can create a new **Direct copy** even when the links are missing.

## Open from Windows Explorer

When the engine starts the desktop from a verified [deployment](../README.md) in `target/use`, Velto checks the `.veltopack` association in the background. It registers an open helper for the current Windows account if possible and can rebuild a missing helper. Automatic registration runs only in the original build directory tree. It skips linked Git worktrees, `target/debug` and independently started GUIs. Building the helper requires Windows PowerShell and the 64-bit .NET Framework C# compiler. The helper uses the Velto application icon. Automatic checks can refresh an older helper that Velto owns while preserving the open command and the user's default app.

Once associated, double-click a `.veltopack` to request a managed desktop session. Explorer grants no access to external media folders. For linked originals, use **File → Open project** and specify the folders.

From `target/use` or `target/debug`, open **Settings → Project packages → Windows file association (.veltopack)**. You can check the status even without an open package.

- **Check association** refreshes the status. Velto preserves existing Windows choices and conflicting entries. Review **Default apps** in Windows if another application opens the file.
- **Remove association → Confirm removal** removes only matching entries owned by this installation and turns off automatic registration for the Windows account. The choice persists across launches, even with a different Velto settings file.
- **Install association → Confirm installation** turns automatic registration back on after a successful install. If the engine or helper is missing, restore the deployment in `target/use`, check again and reinstall when offered.

## Recover unsaved work

If saving fails because the package changed, was replaced or became inaccessible, keep both versions. Even a replacement with identical bytes can cause a conflict. While the session is available, try **File → Save copy** with a new name outside the workspace. This preserves a separate copy and leaves the original session's unsaved state intact.

After an interruption Velto can reuse a verified, matching workspace. If reopening reports a workspace conflict, follow the path in the error.

1. Check **Sessions** first. If an engine still owns the workspace, return to that session. Never move a live workspace.
2. Once no session uses it, move the entire `Tour.veltopack.workspace` directory aside. Keep its contents together, including hidden files. Reopen `Tour.veltopack` to get the last saved version. Use a name such as `Tour-recovered` without the `.veltopack.workspace` suffix. Velto reserves that suffix even if you move the folder to a different location.
3. Review the recovered `files/project.velto` and its resources separately. Keep the recovery directory intact. Compare the text with **Source** in a separate package copy, reapply the desired edits and import any missing media through authorized paths. Verify the saved copy before discarding any recovery files.

## API examples

To open an existing linked package, send this JSON request to `velto-engine --manage` on standard input. Supply the absolute project path and only the required media folders. The [launcher](../tools/Start-Velto.ps1) also selects a managed session automatically for `.veltopack` files.

```json
{"op":"open_session","project":"D:/Projects/Tour.veltopack","desktop":true,"media_dirs":["D:/Takes"]}
```

Use the following [engine commands](guide.md) on a connection that exposes them in `describe`. Send one JSON object per WebSocket message. In a managed session the verified desktop can request a copy with the required permissions. Saving the current package requires global `files` and `edit` capabilities. Ordinary participant snapshots expose the package path in `document.file` and omit the private `package` field.

```jsonl
{"op":"get"}
{"op":"pack_project","revision":7,"path":"D:/Projects/Tour.veltopack","media_mode":"symlink"}
{"op":"pack_project","revision":7,"path":"D:/Projects/Tour.veltopack","media_mode":"symlink","preview_id":"REPLACE_WITH_PREVIEW_ID"}
```

Use the current `result.revision`. The preview writes nothing and returns `created: false`, `files`, `media_bytes` and `preview_id`. Review the list, then repeat with the returned token. Success returns `created: true`, `project_id` and the package path in `project`. Omit `media_mode` in both calls to copy the media. For a folder, use `collect_project` and a directory path in both calls. When working from a package, supply an absolute output path outside the workspace. On `conflict`, refresh and preview again. On a private desktop, a reply containing `package_access` lists files awaiting approval. Its token only requests a preview. Confirm with the new preview token from the same connection. CLI and script requests still need their existing media permissions.

In a [trusted script](automation.md), invoke `velto.pack_project` or `velto.collect_project` alone with `actions.invoke`, `project.read`, `media.read`, `plugins.read`, `files.read` and `files.write`. Read `collection` on the completed job and confirm in a separate run. These grants do not expand the engine's media directories.

After opening the linked package, read `result.package` from `get` or `sync` for `path`, `media_mode`, `dirty`, `error` and `links`. Substitute the new session's revision and the exact relative link path.

```jsonl
{"op":"relink_media_link","revision":3,"path":"Media/0001-voice.wav","source":"D:/Takes/voice.wav"}
{"op":"save_package","revision":3}
```

Check for `saved: true`. A manual `save_package` rewrites the open package even when `dirty` is false. It cannot override a conflict. Saving alone does not repair a media error.

## Contents and limits

The uncompressed version 1 format contains the project, its retained resource index and referenced blobs when present, all package-owned media, and either copies of external media or a link manifest. It excludes plug-in binaries, external files named inside opaque plug-in state, backups, undo stacks, settings and permissions. An integrity check detects corruption. It grants no access or trust.

| Item | Limit |
| --- | --- |
| Media in either mode, including frozen audio | 4,096 distinct local WAV or AIFF files (`.wav`, `.aif`, `.aiff`), 256 MiB each, 1 GiB total |
| Package | 16,384 entries, 4 MiB header. The workspace rejects package files larger than 2 GiB. |
| Project and manifests | 4 MiB project text, 8 MiB link manifest, 64 MiB resource index |
| Resource blobs | 64 MiB each, 256 MiB total |

Use ordinary files on local disks. Avoid drive roots, network shares, parent traversal, hard links, unmanaged symbolic links and Windows reparse points. Keep unrelated files out of the workspace. Saving can fail if it contains extra files or references media outside the package layout. Import new sources through the media browser.
