# Create, open and save project packages

English | [中文](project-packages.zh.md)

Choose **Direct copy** to send someone a single `.veltopack` with its media. Choose **Symbolic links** to keep using the original files on the same machine. In a managed session, use **Save current package** to publish workspace changes when authorized or **Keep my draft** to resume later.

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

**Embedded media.** Both modes keep the actual bytes for [frozen tracks](guide.md), recorded takes, consolidated clips and files imported with a direct `edit_media` request. This includes retained versions. These copies travel with the package and stay out of **Package media links**. In a managed session these results stay in the workspace until you save the package. In a direct session saving one of these results also saves pending edits.

**Protect the originals.** Velto checks the manifest and reads each original through the session's media permissions. Creating, repairing or cleaning up a managed link leaves the target untouched. An external editor writing through that link can change the original. For independent edits, create a direct copy first. Avoid making links to files inside a temporary package workspace.

## Open and save changes

1. Choose **File → Open project** and select the `.veltopack`. For linked media, enter the trusted folders under **Allowed media folders**, one absolute path per line. Choose **Open or focus**. The manager opens a separate project window or focuses the existing one. The current project stays open.
2. Check **Settings → Project packages** for the package path, mode, errors and unsaved changes. Velto verifies the package and manages the working files. The [history storage location](studio.md) is configured separately. Allow space for extraction, drafts and a temporary replacement package. On Windows Velto tries to hide new workspaces. To locate one, enable **View → Show → Hidden items** in File Explorer. Hidden directories still take space. Existing directories keep their attributes.
3. If you edited **Source → Raw source**, choose **Save project** to apply that window's text to the working copy. In a managed session this updates the current workspace. Check its pending changes and your save permission. Choose **File → Save current package**, verify the path and choose **Save current package** in the dialog to write back to the original file. The engine checks the project, workspace and original package before replacing the package atomically. To change media modes, create a new package.

**Direct sessions.** When you start the engine without the Manager, clients share one working copy, selection and undo history. Saving the package preserves the revision and history. Save before stopping the engine. Personal drafts and the managed recovery dialog are unavailable.

Relative destinations for new projects, templates, recovery and exports resolve beside the outer package. For a new source or replacement, use **Browser → Media** with a WAV or AIFF in an authorized directory. Velto checks the bytes and copies them into the package. Keep workspace files under Velto's control. Links into temporary package storage are refused.

## Work with a managed workspace

Each connection chooses its [workspace](collaboration.md) when binding. Owners and Editors with direct editing rights default to `shared`. They can choose `independent` to work separately. Contributors, Reviewers and Viewers stay isolated. Connections in one workspace share its pending edits and undo and redo history, even across Actors. Each connection has its own selection. Editing, undoing and redoing leave the saved package unchanged.

When reconnecting with `bind_session`, supply your credential and choose the same workspace. Without it, even the same display name creates a separate viewer if enrollment succeeds. A name alone grants no access to your draft, history or permissions. Naming a client `desktop` does not authenticate it as the desktop.

Open **Settings → Collaboration → My draft** to compare **Draft base** with **Shared revision**. If behind, preview `sync_workspace` before merging the latest saved changes into the draft. Saving the shared workspace can include edits by other participants. Velto rechecks permissions and tries to merge independent edits with the latest saved version. A conflict leaves the draft available and publishes none of the changes. Saving changes advances the shared revision and automatically creates a Git commit. Undo and redo remain available within the configured limits.

With **Inside the project package** selected in [History settings](studio.md), saving a managed shared workspace includes its retained history as a protected final member, `.velto-workspace-history`. Velto checks the member with the package and keeps it out of the editable files. On reopening, the local recovery journal takes precedence. If there is no local journal, the same Windows account can restore the saved steps. Other accounts can still open the saved project. Independent drafts and unsaved work stay outside the package.

If you need approval, enter a **Proposal title** and choose **Submit for review** when available. Normal note and curve edits can be reviewed even if Velto kept earlier versions locally. Private media, plugin state files and resource protection changes cannot accompany a text proposal. Each submitted version has a fixed diff. The author can update or withdraw a pending draft proposal. In **Settings → Collaboration → Proposals**, choose **Review proposal** to inspect the current version and its diff. **Accept proposal** publishes the reviewed changes to the shared project and the original package, excluding later edits and the reviewer's own draft.

Automatic backups use the saved version. A Git snapshot tag identifies a saved commit. Neither includes pending edits. To keep working later, choose **Keep my draft**. If the resource inventory changed while you were away, a kept draft with private resource changes may reopen as an isolated copy. Use **File → Save copy** to preserve it separately.

### Close a managed window

If **Close project?** shows unapplied Source edits, choose **Apply to my draft** before committing or keeping them. **Review source** returns to the editor. If the revision changed, copy your text before reloading and merging. In a shared workspace, **Discard local Source edits and leave workspace** drops only that window's unapplied text. Apply or review it before choosing what to do with the workspace.

| Choice | Result |
| --- | --- |
| **Commit to project** | Runs `save_package` like **Save current package**. Success publishes the workspace changes and closes the window. |
| **Keep my draft** | Retains this draft revision and its private resources locally without publishing. Use the same account, participant identity, package path and workspace to resume. Retained undo and redo depend on your history limits. Keep the draft again after further edits. |
| **Discard my draft** | Reloads the saved version. In a shared workspace, this choice requires management rights, exclusive use and only your own edits and history. Otherwise choose **Keep shared workspace and close**. **Discard my draft and local Source edits** also drops the text in this window. Other workspaces keep their drafts. |
| **Stay open** | Leaves the window open. This cannot retract a request already sent. |

For a package with a temporary project ID, such as the starter Sketch, you can keep the shared workspace locally. Reopen the unchanged original file at the same path under the same Windows account. A replacement file, even a byte-for-byte copy, cannot claim that draft. Each open still gets a fresh temporary project ID and separate grants.

An independent workspace requires a saved project ID to resume across sessions. **File → Save project ID** adds the ID to the working text. Committing it also publishes the other pending edits in the workspace. To preserve your edits separately, use **File → Save copy**. In an independent workspace, **My draft** also lets you keep your draft without closing or choose **Discard my draft… → Confirm discard**.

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

The write-ahead log (WAL) and periodic workspace snapshots support recovery of unsaved edits independently of undo history. Recovering a draft does not create a Git commit. Check what was recovered before saving.

After an interruption, check **Settings → Sessions** first. Return to the running session if it still owns the workspace. Never move a live workspace. Reopen the outer `.veltopack` through the Manager. If Velto cannot safely inspect the old workspace, keep the directory intact and note the path in the error.

An earlier shared workspace may contain other people's edits. Only the verified desktop with the `owner` role and project-wide `manage`, `edit` and `files` permissions can see and resolve the recovery prompt. Check the package path in the **Recover an earlier workspace?** dialog. A version 1 workspace identifies the package path but cannot prove which saved version the edits started from.

- **Restore to my draft** loads the recoverable changes into an isolated personal draft. The workspace and saved package must have the same persistent project ID. This choice is unavailable if your draft already has uncommitted changes or the contents fail validation. Use **File → Save copy** with a new name or **Keep my draft**. Even after reopening, the isolated draft cannot be committed to the original package or submitted for review.
- **Back up the workspace and open the saved version** continues with the saved package without importing the old edits. If restore is unavailable, you can still choose this option or cancel.
- **Cancel** closes the window without sending a recovery request. The old workspace and package stay in place.

Both successful recovery actions preserve the entire original directory beside the package under a new `Recovered-….veltopack.workspace` name. Note the path in **Workspace backup saved**. Neither action rewrites the package. Keep the directory intact until you verify your separate copy. Only a `.veltopack` can be opened as a project.

## API examples

To open an existing linked package, send this JSON request to `velto-manager --request` on standard input. Supply the absolute project path and only the required media folders. The [launcher](../tools/Start-Velto.ps1) also selects a managed session automatically for `.veltopack` files.

```json
{"op":"open_session","project":"D:/Projects/Tour.veltopack","desktop":true,"media_dirs":["D:/Takes"]}
```

Use the following [engine commands](guide.md) on a connection that exposes them in `describe`. Send one JSON object per WebSocket message. In a managed session the verified desktop can request a copy with the required permissions. Ordinary bound participants see the workspace `draft` and only `path` and `dirty` under `package`. Use `draft_status` to check `workspace`, `can_save`, `behind`, `revision`, `base_revision` and `shared_revision`. Use `shared_snapshot` to read the published document without switching drafts.

```jsonl
{"op":"get"}
{"op":"pack_project","revision":7,"path":"D:/Projects/Tour.veltopack","media_mode":"symlink"}
{"op":"pack_project","revision":7,"path":"D:/Projects/Tour.veltopack","media_mode":"symlink","preview_id":"REPLACE_WITH_PREVIEW_ID"}
```

Use the current `result.revision`. The preview writes nothing and returns `created: false`, `files`, `media_bytes` and `preview_id`. Review the list, then repeat with the returned token. Success returns `created: true`, `project_id` and the package path in `project`. Omit `media_mode` in both calls to copy the media. For a folder, use `collect_project` and a directory path in both calls. When working from a package, supply an absolute output path outside the workspace. On `conflict`, refresh and preview again. On a private desktop, a reply containing `package_access` lists files awaiting approval. Its token only requests a preview. Confirm with the new preview token from the same connection. CLI and script requests still need their existing media permissions.

In a [trusted script](automation.md), invoke `velto.pack_project` or `velto.collect_project` alone with `actions.invoke`, `project.read`, `media.read`, `plugins.read`, `files.read` and `files.write`. Read `collection` on the completed job and confirm in a separate run. These grants do not expand the engine's media directories.

On the verified desktop, read `result.package` from `get` or `sync` for `path`, `media_mode`, `dirty`, `error` and `links`. Substitute the current workspace revision and the exact relative link path. Wait for the repair reply and use its `result.revision` for the save. Here the managed draft advances from 3 to 4.

```jsonl
{"op":"relink_media_link","revision":3,"path":"Media/0001-voice.wav","source":"D:/Takes/voice.wav"}
{"op":"save_package","revision":4,"message":"Relink voice recording"}
```

Check for `saved: true`. Direct publication in a managed session requires `edit` and `save`. Owners have `save` by default and Editors need an explicit grant. Contributors use proposals. The changes must fit the current grant. Publishing media files or a link manifest also requires `files` and unrestricted track access. With no changes, `save_package` verifies the original without rewriting it. In a direct session it rewrites even a clean package. Saving cannot override a conflict or repair a media error.

For a managed draft, send your current `revision` with `keep_draft`, `discard_draft` or `submit_draft`. Include `title` for review. Only the authorized desktop can use `resolve_workspace_recovery` with the current `revision`, the `id` from `package.recovery` and `action` set to `restore` or `discard`. Both return `preserved_path`. Here `discard` skips importing the old edits and preserves the directory.

## Contents and limits

The uncompressed version 1 format contains the project, its retained resource index and referenced blobs when present, all package-owned media, and either copies of external media or a link manifest. By default, undo and redo history stays local. The optional `.velto-workspace-history` member stores protected steps from a saved shared workspace. Packages exclude plug-in binaries, external files named inside opaque plug-in state, backups, settings and permissions. An integrity check detects corruption. It grants no access or trust.

| Item | Limit |
| --- | --- |
| Media in either mode, including frozen audio | 4,096 distinct local WAV or AIFF files (`.wav`, `.aif`, `.aiff`), 256 MiB each, 1 GiB total |
| Package | 16,384 entries, 4 MiB header. The workspace rejects package files larger than 2 GiB. |
| Project and manifests | 4 MiB project text, 8 MiB link manifest, 64 MiB resource index |
| Resource blobs | 64 MiB each, 256 MiB total |

Use ordinary files on local disks. Avoid drive roots, network shares, parent traversal, hard links, unmanaged symbolic links and Windows reparse points. Keep unrelated files out of the workspace. Saving can fail if it contains extra files or references media outside the package layout. Import new sources through the media browser.
