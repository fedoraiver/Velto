# Create, open and save project packages

English | [中文](project-packages.zh.md)

Choose **Direct copy** to send someone a single `.veltopack` with its media. Choose **Symbolic links** to keep using the original files on the same machine. In a managed session, choose **Save current package** to publish your edits or **Keep my draft** to resume privately later.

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

**Embedded media.** Both modes keep the actual bytes for [frozen tracks](guide.md), recorded takes, consolidated clips and files imported with a direct `edit_media` request. This includes retained versions. These copies travel with the package and stay out of **Package media links**. In a managed session these results belong to your draft until you commit. In a direct session saving one of these results also saves pending edits.

**Protect the originals.** Velto checks the manifest and reads each original through the session's media permissions. Creating, repairing or cleaning up a managed link leaves the target untouched. An external editor writing through that link can change the original. For independent edits, create a direct copy first. Avoid making links to files inside a temporary package workspace.

## Open and save changes

1. Choose **File → Open project** and select the `.veltopack`. For linked media, enter the trusted folders under **Allowed media folders**, one absolute path per line. Choose **Open or focus**. The manager opens a separate project window or focuses the existing one. The current project stays open.
2. Check **Settings → Project packages** for the package path, mode, errors and unsaved changes. Velto verifies the package and manages working files beside it. Allow space for extraction, drafts and a temporary replacement package. On Windows Velto tries to hide new workspaces. To locate one, enable **View → Show → Hidden items** in File Explorer. Hidden directories still take space. Existing directories keep their attributes.
3. If you edited **Source → Raw source**, choose **Save project** to apply that window's text to the working copy. In a managed session this updates your personal draft. Choose **File → Save current package**, verify the path and choose **Save current package** in the dialog to write back to the original file. The engine checks the project, workspace and original package before replacing the package atomically. To change media modes, create a new package.

**Direct sessions.** When you start the engine without the Manager, clients share one working copy, selection and undo history. Saving the package preserves the revision and history. Save before stopping the engine. Personal drafts and the managed recovery dialog are unavailable.

Relative destinations for new projects, templates, recovery and exports resolve beside the outer package. For a new source or replacement, use **Browser → Media** with a WAV or AIFF in an authorized directory. Velto checks the bytes and copies them into the package. Keep workspace files under Velto's control. Links into temporary package storage are refused.

## Work with a personal draft

In a managed package, connections authenticated as the same participant (`actor_id`) share one draft and its undo and redo history. Each connection has its own selection. Editing, undoing and redoing never publish changes automatically. Other participants see the last published version and their own edits.

When reconnecting with `bind_session`, supply your credential. Without it, even the same display name creates a separate viewer if enrollment succeeds. A name alone grants no access to your draft, history or permissions. Naming a client `desktop` does not authenticate it as the desktop.

Open **Settings → Collaboration → My draft** to compare **Draft base** with **Shared revision**. When you commit, Velto rechecks your permissions and tries to merge independent edits with the latest shared version. A conflict leaves your draft available and publishes none of your changes. A successful commit of changes advances the shared revision and clears your draft's undo and redo history.

If you need approval, enter a **Proposal title** and choose **Submit for review** when available. Normal note and curve edits can be reviewed even if Velto kept earlier versions locally. Private media, plugin state files and resource protection changes cannot accompany a text proposal. Submission shares a fixed diff for review. In **Settings → Collaboration → Proposals**, choose **Review proposal** to inspect the diff. **Accept proposal** publishes the reviewed changes to the shared project and the original package, excluding later edits and the reviewer's own draft.

Automatic backups of managed packages use the published version. To retain unpublished edits, choose **Keep my draft**. If the resource inventory changed while you were away, a kept draft with private resource changes may reopen as an isolated copy. Use **File → Save copy** to preserve it separately.

### Close a managed window

If **Close project?** shows unapplied Source edits, choose **Apply to my draft** before committing or keeping them. **Review source** returns to the editor. If the revision changed, copy your text before reloading and merging.

| Choice | Result |
| --- | --- |
| **Commit to project** | Runs the same `save_package` operation as **Save current package**. Success publishes your changes and closes the window. |
| **Keep my draft** | Saves this draft revision and its private resources locally without publishing. Reopen the same package at the same path under the same account and participant identity. A new session restores the draft without its undo or redo history. Keep it again after further edits. |
| **Discard my draft** | Removes your kept draft and resets all connections using your identity to the latest shared version. **Discard my draft and local Source edits** also drops the text in this window. Other participants' drafts are unaffected. |
| **Cancel** | Leaves the window open. While waiting for a reply, **Stay open** cannot retract a request already sent. |

Keeping a changed draft requires a persistent project ID. If the ID is temporary, use **File → Save project ID** and commit the change before relying on recovery across sessions. This commit also publishes any other pending edits in your draft. To preserve your edits separately, use **File → Save copy**. In **My draft** you can also keep your draft without closing, or choose **Discard my draft… → Confirm discard**.

If a request fails or the connection drops, check your draft before retrying. The Manager refuses to close a session while any participant has changes they have neither committed nor kept. Reopen the window from **Settings → Sessions** if necessary. For `permissions_mismatch`, resolve pending drafts, close the window, disconnect participants and finish outstanding work. Close the session from another window's **Sessions** page, then reopen with the required media folders.

## Repair a moved original

1. Open the linked package with access to the new location. Velto checks the originals before rebuilding links. If restoration fails, look for the error under **Settings → Project packages**.
2. Expand **Package media links** and select the affected path, or enter it exactly, for example `Media/0001-voice.wav`. Enter the original's new absolute path and choose **Relink original**.
3. Check for further errors and repeat for other moved files. Choose **File → Save current package** to keep the updated paths.

The replacement must match the recorded length and SHA-256. Repair updates the link and manifest for all placements and retained versions sharing that path. It leaves the project text and undo history unchanged. A changed link advances the draft revision in a managed session. In a direct session the revision stays the same. A different recording requires a media reference edit. Velto refuses to overwrite an unrelated file or an unexpected link. If the system cannot create links but the recorded originals remain authorized and intact, you can create a new **Direct copy** even when the links are missing.

## Open from Windows Explorer

When the engine starts the desktop from a verified [deployment](../README.md) in `target/use`, Velto checks the `.veltopack` association in the background. It registers an open helper for the current Windows account if possible and can rebuild a missing helper. Automatic registration runs only in the original build directory tree. It skips linked Git worktrees, `target/debug` and independently started GUIs. Building the helper requires Windows PowerShell and the 64-bit .NET Framework C# compiler. The helper uses the Velto application icon. Automatic checks can refresh an older helper that Velto owns while preserving the open command and the user's default app.

Once associated, double-click a `.veltopack` to request a managed desktop session. Explorer grants no access to external media folders. For linked originals, use **File → Open project** and specify the folders.

From `target/use` or `target/debug`, open **Settings → Project packages → Windows file association (.veltopack)**. You can check the status even without an open package.

- **Check association** refreshes the status. Velto preserves existing Windows choices and conflicting entries. Review **Default apps** in Windows if another application opens the file.
- **Remove association → Confirm removal** removes only matching entries owned by this installation and turns off automatic registration for the Windows account. The choice persists across launches, even with a different Velto settings file.
- **Install association → Confirm installation** turns automatic registration back on after a successful install. If the engine or helper is missing, restore the deployment in `target/use`, check again and reinstall when offered.

## Recover unsaved work

If saving fails because the package changed, was replaced or became inaccessible, keep both versions. Even a replacement with identical bytes can cause a conflict. While the session is available, try **File → Save copy** with a new name outside the workspace. This preserves a separate copy and leaves the original session's unsaved state intact.

After an interruption, check **Settings → Sessions** first. Return to the running session if it still owns the workspace. Never move a live workspace. Reopen the outer `.veltopack` through the Manager. If Velto cannot safely inspect the old workspace, keep the directory intact and note the path in the error.

An earlier shared workspace may contain other people's edits. Only the verified desktop with the `owner` role and project-wide `manage`, `edit` and `files` permissions can see and resolve the recovery prompt. Check the package path in the **Recover an earlier workspace?** dialog. A version 1 workspace identifies the package path but cannot prove which saved version the edits started from.

- **Restore to my draft** loads the recoverable changes into an isolated personal draft. The workspace and saved package must have the same persistent project ID. This choice is unavailable if your draft already has uncommitted changes or the contents fail validation. Use **File → Save copy** with a new name or **Keep my draft**. Even after reopening, the isolated draft cannot be committed to the original package or submitted for review.
- **Back up the workspace and open the saved version** continues with the saved package without importing the old edits. If restore is unavailable, you can still choose this option or cancel.
- **Cancel** closes the window without sending a recovery request. The old workspace and package stay in place.

Both successful recovery actions preserve the entire original directory beside the package under a new `Recovered-….veltopack.workspace` name. Note the path in **Workspace backup saved**. Neither action rewrites the package. Keep the directory intact until you verify your separate copy. Only a `.veltopack` can be opened as a project.

## API examples

To open an existing linked package, send this JSON request to `velto-engine --manage` on standard input. Supply the absolute project path and only the required media folders. The [launcher](../tools/Start-Velto.ps1) also selects a managed session automatically for `.veltopack` files.

```json
{"op":"open_session","project":"D:/Projects/Tour.veltopack","desktop":true,"media_dirs":["D:/Takes"]}
```

Use the following [engine commands](guide.md) on a connection that exposes them in `describe`. Send one JSON object per WebSocket message. In a managed session the verified desktop can request a copy with the required permissions. Ordinary bound participants see their own `draft` and only `path` and `dirty` under `package`. Use `draft_status` for your revision, `base_revision` and `shared_revision`. Use `shared_snapshot` to read the published document without switching drafts.

```jsonl
{"op":"get"}
{"op":"pack_project","revision":7,"path":"D:/Projects/Tour.veltopack","media_mode":"symlink"}
{"op":"pack_project","revision":7,"path":"D:/Projects/Tour.veltopack","media_mode":"symlink","preview_id":"REPLACE_WITH_PREVIEW_ID"}
```

Use the current `result.revision`. The preview writes nothing and returns `created: false`, `files`, `media_bytes` and `preview_id`. Review the list, then repeat with the returned token. Success returns `created: true`, `project_id` and the package path in `project`. Omit `media_mode` in both calls to copy the media. For a folder, use `collect_project` and a directory path in both calls. When working from a package, supply an absolute output path outside the workspace. On `conflict`, refresh and preview again. On a private desktop, a reply containing `package_access` lists files awaiting approval. Its token only requests a preview. Confirm with the new preview token from the same connection. CLI and script requests still need their existing media permissions.

In a [trusted script](automation.md), invoke `velto.pack_project` or `velto.collect_project` alone with `actions.invoke`, `project.read`, `media.read`, `plugins.read`, `files.read` and `files.write`. Read `collection` on the completed job and confirm in a separate run. These grants do not expand the engine's media directories.

On the verified desktop, read `result.package` from `get` or `sync` for `path`, `media_mode`, `dirty`, `error` and `links`. Substitute your draft revision and the exact relative link path. Wait for the repair reply and use its `result.revision` for the save. Here the managed draft advances from 3 to 4.

```jsonl
{"op":"relink_media_link","revision":3,"path":"Media/0001-voice.wav","source":"D:/Takes/voice.wav"}
{"op":"save_package","revision":4}
```

Check for `saved: true`. In a managed session, direct publication requires `edit` and a role other than `contributor`. The changes must fit your current permissions. Publishing media files or a link manifest also requires `files` and unrestricted track access. With no changes, `save_package` verifies the original without rewriting it. In a direct session it rewrites even a clean package. Saving cannot override a conflict or repair a media error.

For a managed draft, send your current `revision` with `keep_draft`, `discard_draft` or `submit_draft`. Include `title` for review. Only the authorized desktop can use `resolve_workspace_recovery` with the current `revision`, the `id` from `package.recovery` and `action` set to `restore` or `discard`. Both return `preserved_path`. Here `discard` skips importing the old edits and preserves the directory.

## Contents and limits

The uncompressed version 1 format contains the project, its retained resource index and referenced blobs when present, all package-owned media, and either copies of external media or a link manifest. It excludes plug-in binaries, external files named inside opaque plug-in state, backups, undo stacks, settings and permissions. An integrity check detects corruption. It grants no access or trust.

| Item | Limit |
| --- | --- |
| Media in either mode, including frozen audio | 4,096 distinct local WAV or AIFF files (`.wav`, `.aif`, `.aiff`), 256 MiB each, 1 GiB total |
| Package | 16,384 entries, 4 MiB header. The workspace rejects package files larger than 2 GiB. |
| Project and manifests | 4 MiB project text, 8 MiB link manifest, 64 MiB resource index |
| Resource blobs | 64 MiB each, 256 MiB total |

Use ordinary files on local disks. Avoid drive roots, network shares, parent traversal, hard links, unmanaged symbolic links and Windows reparse points. Keep unrelated files out of the workspace. Saving can fail if it contains extra files or references media outside the package layout. Import new sources through the media browser.
