# Create, open and save project packages

English | [中文](project-packages.zh.md)

Before saving, open **Raw source** in **Source** and apply or discard any pending text. Choose **Save project** there to apply the text to the workspace. Then choose a command from **File**.

| Command | Factory shortcut | What happens |
| --- | --- | --- |
| **Save** | Ctrl+S | Writes the whole workspace to the original package without a confirmation dialog. In a shared workspace this includes other editors' pending changes. |
| **Save As…** | Ctrl+Shift+S | Creates an independent package and asks the Manager to open and focus its window. The original stays open. |
| **Save a copy…** | None | Creates the same kind of independent package and leaves you working in the original. |

Shortcuts depend on your bindings and the focused control. The factory shortcuts above are inactive in text fields and the terminal. For reusable setups, choose **Save as template** in **File**. Use a package to include media.

## Create a package or folder

1. Open the source project with read access to every external media folder it needs, including earlier versions. In the [PowerShell launcher](../tools/Start-Velto.ps1), pass `-MediaDir @('D:\Takes', 'D:\Samples')`. With the engine, repeat `--media-dir` for each folder. Choose only trusted local folders.
2. In **File**, choose **Save As…** or **Save a copy…**. Enter an unused name such as `Tour.veltopack` in an existing, writable local folder outside the workspace. Even if someone moved the original, choose a different path. For a directory archive, choose **Collect project** in **File** and enter a new folder name. Relative destinations start beside the current package.
3. Select a media mode and choose **Preview**. Review each source, its path under `Media/` and the total source bytes. Both modes read the originals and include media from unused and protected resource versions. A missing or unauthorized file can block the whole operation. When the private desktop requests access for a direct package copy, check each absolute path before approving. This authorizes only the listed files for this copy. You have two minutes from the first request to finish confirmation. Cancel if any path is unexpected.
4. Confirm with **Save and open** or **Save a copy**. For an archive, choose **Export portable folder** or **Export folder with links**. Preview again if the project, resources, media, destination or mode changes. Creation never overwrites an existing destination.

**What the new project contains.** If you save A as B, B gets the current workspace contents, including applied but unpublished edits, retained resource versions, protection flags and stored plug-in state. B has a new persistent project ID and starts with empty undo and redo stacks. It inherits no Git history from A. A keeps its original file, ID, pending changes, revision and history. Undo in A cannot remove B.

**After Save As.** Creating B and switching windows are separate steps. On Windows, Velto reports a switch only after verifying B's path, project ID and foreground window. If Velto saved B but could not confirm that it opened the right project and brought its window to the front, check the saved path and **Sessions** in **Settings** before retrying. A's window still edits A. Access to external media folders does not carry over. For linked originals, use **Open project** with the required folders.

Velto opens `.veltopack` files. If you export a folder, keep its `project.velto`, `Media/`, `.velto-resources/` and `.velto-links.json` together when present.

| Mode | What travels with the project | What to authorize when opening |
| --- | --- | --- |
| **Direct copy** (`copy`, default) | Each distinct source path after resolution contributes one byte-for-byte copy. Embedded media keep their `Media/` paths. | Use this mode to send the package with its media. Velto reads verified members without a separate grant for the workspace directory. |
| **Symbolic links** (`symlink`) | For external media, a folder contains file links. A package stores only the link manifest for those files. Sharing the manifest reveals the originals' absolute paths, byte counts and SHA-256 fingerprints. | Approve the folders containing the originals. Creating links also requires operating system permission, including during package creation. |

**Embedded media.** Both modes keep the actual bytes for [frozen tracks](guide.md), recorded takes, consolidated clips and files imported with a direct `edit_media` request. This includes retained versions. These copies travel with the package and stay out of **Package media links**. In a managed session these results stay in the workspace until you save the package. In a direct session saving one of these results also saves pending edits.

**Protect the originals.** Velto checks the manifest and reads each linked original with the session's media permissions. Creating, repairing or cleaning up a managed link leaves the target untouched. An external editor writing through that link can change the original. For independent edits, create a direct copy first. Velto refuses to turn ordinary media embedded in a temporary workspace into symbolic links.

## Open and save changes

1. In **File**, choose **Open project** and select the `.veltopack`. For linked media, enter the trusted folders under **Allowed media folders**, one absolute path per line. Choose **Open or focus**. The Manager opens a separate project window or focuses the existing one. The current project stays open.
2. In **Settings**, check **Project packages** for the package path, mode, errors and unsaved changes. Velto verifies the package and manages the working files. You can set the [history storage location](studio.md) separately. Allow space for extraction, drafts and a temporary replacement package. On Windows Velto tries to hide new workspaces. To locate one in File Explorer, open **View**, choose **Show** and enable **Hidden items**. Hidden directories still take space. Existing directories keep their attributes.
3. Check the workspace and path before choosing **Save** in **File**. In a managed session you need `edit` and `save` for the changes you publish. The engine checks the project, workspace and original file before replacing the package atomically. To change media modes, create a new package.

**First save.** If the package header has no ID, as in `velto 1`, the first save makes the ID assigned at opening persistent, even without other edits. Velto writes `velto 1 id …` and transfers any resource index to that ID. You do not need to run `persist_project_id` first. Saving adds no undo step. It carries the ID through retained undo and redo steps and removes steps that only toggled the ID. You can still undo musical edits without removing the saved ID.

**Direct sessions.** When you start the engine without the Manager, clients share one working copy, selection and undo history. The first save advances the working revision if it adds the ID to the text. Later saves preserve the revision and history. Save before stopping the engine. Personal drafts and the managed recovery dialog are unavailable.

If a save reports a source conflict, read the current text and revision again. Merge any external changes before retrying. Even a valid edit that keeps the same project ID can conflict. Velto ignores one leading UTF-8 byte order mark when comparing the working text with the request. The exact bytes in the save preview must still match at publication.

Relative destinations for new projects, templates, recovery and exports resolve beside the outer package. For a new source or replacement, open **Media** in **Browser** and choose a WAV or AIFF in an authorized directory. Velto checks the bytes and copies them into the package. Keep workspace files under Velto's control. Velto refuses links into temporary package storage.

## Work with a managed workspace

Each connection chooses its [workspace](collaboration.md) when binding. Owners and Editors with direct editing rights default to `shared`. They can choose `independent` to work separately. Contributors, Reviewers and Viewers stay isolated. Connections in one workspace share its pending edits and undo and redo history, even across Actors. Each connection has its own selection. Editing, undoing and redoing leave the saved package unchanged.

When reconnecting with `bind_session`, supply your credential and choose the same workspace. Without it, even the same display name creates a separate viewer if enrollment succeeds. A name alone grants no access to your draft, history or permissions. Naming a client `desktop` does not authenticate it as the desktop.

In **Settings**, open **Collaboration** and check **My draft**. Compare **Draft base** with **Shared revision**. If your draft is behind, preview `sync_workspace` before merging the latest saved changes. Velto rechecks the saving participant's permissions against the full change. Saving an independent workspace can merge it with the latest saved version. Other workspaces keep their unpublished edits. A merge conflict leaves the draft available and publishes none of the changes.

Saving changes advances the shared revision. Velto prepares a Git commit before writing the package and updates the branch afterwards. If that update fails, check the saved file and the reported recovery information before retrying. Undo and redo remain available within the configured limits.

**First Git snapshot.** When a save first adds a project ID, its parent snapshot contains the original package without that ID. `restore_snapshot` requires the same persistent ID, so it cannot restore this parent. `revert_commit` checks both the commit and its parent, so it cannot reverse the first save either. Use retained undo steps for individual edits.

With **Inside the project package** selected in [History settings](studio.md), saving a managed shared workspace includes its retained history as a protected final member, `.velto-workspace-history`. Velto checks the member with the package and keeps it out of the editable files. On reopening, the local recovery journal takes precedence. If there is no local journal, the same Windows account can restore the saved steps. Other accounts can still open the saved project. Independent drafts and unsaved work stay outside the package.

If you need approval, enter a **Proposal title** and choose **Submit for review** when available. You can submit normal note and curve edits even if Velto kept earlier versions locally. A text proposal cannot include private media, plugin state files or resource protection changes. Each submitted version has a fixed diff. The author can update or withdraw a pending draft proposal. In **Settings**, open **Collaboration** and find **Proposals**. Choose **Review proposal** to inspect the current version and its diff. **Accept proposal** publishes the reviewed changes to the shared project and the original package, excluding later edits and the reviewer's own draft.

Automatic backups use the saved version. A Git snapshot tag identifies a saved commit. Neither includes pending edits. To keep working later, choose **Keep my draft**. If the resource inventory changed while you were away, a kept draft with private resource changes may reopen as an isolated copy. Choose **Save a copy…** in **File** to preserve it separately.

### Close a managed window

If **Close project?** shows unapplied Source edits, choose **Apply to my draft** before committing or keeping them. **Review source** returns to the editor. If the revision changed, copy your text before reloading and merging. In a shared workspace, **Discard local Source edits and leave workspace** drops only that window's unapplied text. Apply or review it before choosing what to do with the workspace.

| Choice | Result |
| --- | --- |
| **Commit to project** | Runs `save_package` like **Save** in **File**. Success publishes the workspace changes and closes the window. |
| **Keep my draft** | Retains this draft revision and its private resources locally without publishing. Use the same account, participant identity, package path and workspace to resume. Retained undo and redo depend on your history limits. Keep the draft again after further edits. |
| **Discard my draft** | Reloads the saved version. In a shared workspace, this choice requires management rights, exclusive use and only your own edits and history. Otherwise choose **Keep shared workspace and close**. **Discard my draft and local Source edits** also drops the text in this window. Other workspaces keep their drafts. |
| **Stay open** | Leaves the window open. This cannot retract a request already sent. |

After a successful close, the engine can exit with a locally retained draft. A cancelled close, a failed save or an incomplete draft retention cannot authorize that exit. Other connected participants can keep working. See [session lifetime](collaboration.md).

For a package with a temporary project ID, such as the starter Sketch, you can keep the shared workspace locally. Reopen the unchanged original file at the same path under the same Windows account. A replacement file, even a byte-for-byte copy, cannot claim that draft. Each open still gets a fresh temporary project ID and separate grants.

An independent workspace requires a saved project ID to resume across sessions. Applying `persist_project_id` to the working text alone does not meet this requirement. To create a separate project without publishing to the original, choose **Save a copy…** in **File**. In an independent workspace, **My draft** also lets you keep your draft without closing. To discard it, choose **Discard my draft…** and then **Confirm discard**.

If a request fails or the connection drops, check your draft before retrying. The Manager refuses to close a session while any participant has changes they have neither committed nor kept. If necessary, reopen the window from **Sessions** in **Settings**. For `permissions_mismatch`, resolve pending drafts, close the window, disconnect participants and finish outstanding work. Close the session from another window's **Sessions** page, then reopen with the required media folders.

## Repair a moved original

1. Open the linked package with access to the new location. Velto checks the originals before rebuilding links. If restoration fails, check **Project packages** in **Settings** for the error.
2. Expand **Package media links** and select the affected path, or enter it exactly, for example `Media/0001-voice.wav`. Enter the original's new absolute path and choose **Relink original**.
3. Check for further errors and repeat for other moved files. Choose **Save** in **File** to keep the updated paths.

The replacement must match the recorded length and SHA-256. Repair updates the link and manifest for all placements and retained versions sharing that path. It leaves the project text and undo history unchanged. A changed link advances the draft revision in a managed session. In a direct session the revision stays the same. A different recording requires a media reference edit. Velto refuses to overwrite an unrelated file or an unexpected link. If the system cannot create links but the recorded originals remain authorized and intact, you can create a new **Direct copy** even when the links are missing.

## Open from Windows Explorer

When the engine starts the desktop from a verified [deployment](../README.md) in `target/use`, Velto checks the `.veltopack` association in the background. It registers an open helper for the current Windows account if possible and can rebuild a missing helper. Automatic registration runs only in the original build directory tree. It skips linked Git worktrees, `target/debug` and independently started GUIs. Building the helper requires Windows PowerShell and the 64-bit .NET Framework C# compiler. The helper uses the Velto application icon. Automatic checks can refresh an older helper that Velto owns while preserving the open command and the user's default app.

After you set up the association, double-click a `.veltopack` to request a managed desktop session. Explorer grants no access to external media folders. For linked originals, choose **Open project** in **File** and specify the folders.

Run Velto from `target/use` or `target/debug`. In **Settings**, open **Project packages** and find **Windows file association (.veltopack)**. You can check the status even without an open package.

- **Check association** refreshes the status. Velto preserves existing Windows choices and conflicting entries. Review **Default apps** in Windows if another application opens the file.
- Choose **Remove association** and then **Confirm removal**. Velto removes only matching entries that this installation owns and turns off automatic registration for the Windows account. The choice persists across launches, even with a different Velto settings file.
- Choose **Install association** and then **Confirm installation**. A successful install turns automatic registration back on. If the engine or helper is missing, restore the deployment in `target/use`, check again and reinstall when offered.

## Recover unsaved work

If saving fails because the package changed, someone replaced it or Velto lost access, keep both versions. Even a replacement with identical bytes can cause a conflict. While the session is available, try **Save a copy…** in **File** with a new name outside the workspace. Verify the new package before closing the original.

**If workspace recovery cannot be updated, keep the session open.** The latest edits may be missing from both the saved package and the recovery journal. A resource validation error can also block **Keep my draft**, **Save** and independent copies. Record the error and leave the workspace, resource manifests and blobs intact. A running window alone does not establish that the edits can be recovered.

The write-ahead log (WAL) and periodic workspace snapshots support recovery of unsaved edits independently of undo history. Recovering a draft does not create a Git commit. Check what was recovered before saving.

After an interruption, check **Sessions** in **Settings** first. Return to the running session if it still owns the workspace. Never move a live workspace. Reopen the outer `.veltopack` through the Manager. If Velto cannot safely inspect the old workspace, keep the directory intact and note the path in the error.

If a save stopped after installing a resource but before updating its references, Velto can open the saved package separately when it verifies every unreferenced addition. It leaves the earlier workspace intact. In a managed session, choose **Back up the workspace and open the saved version**. You cannot restore a partial installation as a draft. A direct session opens only the saved version and keeps the earlier workspace locked until you exit. Leave the workspace and nearby `.velto-install-….veltopack.workspace` and `.velto-stage-….veltopack.workspace` directories in their original locations. The receipts apply only there. If a file is unexplained or its receipt no longer matches, opening can still fail.

An earlier shared workspace may contain other people's edits. Only the verified desktop with the `owner` role and project-wide `manage`, `edit` and `files` permissions can see and resolve the recovery prompt. Check the package path in the **Recover an earlier workspace?** dialog. A version 1 workspace identifies the package path but cannot prove which saved version the edits started from.

- **Restore to my draft** loads the recoverable changes into an isolated personal draft. The workspace and saved package must have the same persistent project ID. This choice is unavailable if your draft already has uncommitted changes or the contents fail validation. Choose **Save a copy…** in **File** with a new name or use **Keep my draft**. Even after reopening, you cannot commit the isolated draft to the original package or submit it for review.
- **Back up the workspace and open the saved version** continues with the saved package without importing the old edits. If restore is unavailable, you can still choose this option or cancel.
- **Cancel** closes the window without sending a recovery request. The old workspace and package stay in place.

Both successful recovery actions preserve the entire original directory beside the package under a new `Recovered-….veltopack.workspace` name. Note the path in **Workspace backup saved**. Neither action rewrites the package. Keep the directory intact until you verify your separate copy. Only a `.veltopack` can be opened as a project.

## API examples

To open an existing linked package, send this JSON request to `velto-manager --request` on standard input. Supply the absolute project path and only the required media folders. The [launcher](../tools/Start-Velto.ps1) also selects a managed session automatically for `.veltopack` files.

```json
{"op":"open_session","project":"D:/Projects/Tour.veltopack","desktop":true,"media_dirs":["D:/Takes"]}
```

Use the following [engine commands](guide.md) on a connection that exposes them in `describe`. Send one JSON object per WebSocket message. In a managed session, `pack_project` and `collect_project` require the verified desktop with project-wide `files` permission. The `save` grant alone cannot authorize a copy. Ordinary bound participants see the workspace `draft` and only `path` and `dirty` under `package`. Use `draft_status` to check `workspace`, `can_save`, `behind`, `revision`, `base_revision` and `shared_revision`. Use `shared_snapshot` to read the published document without switching drafts.

```jsonl
{"op":"get"}
{"op":"pack_project","revision":7,"path":"Tour-copy.veltopack"}
{"op":"pack_project","revision":7,"path":"Tour-copy.veltopack","preview_id":"REPLACE_WITH_PREVIEW_ID"}
```

Use the current `result.revision`. The preview creates no output and returns `created: false`, `files`, `media_bytes` and `preview_id`. Review the list, then repeat with the returned token. Success returns `created: true`, the new `project_id` and the absolute package path in `project`. Both desktop copy commands use `pack_project`. Only **Save As…** follows creation with a separate Manager request to open the new project.

The example copies media beside the current package into `Tour-copy.veltopack`. For links, set `media_mode` to `symlink` in both calls. For a folder, use `collect_project` and a directory path in both calls. On `conflict`, refresh and preview again. On a private desktop, a reply containing `package_access` lists files awaiting approval. Its token only requests a preview. Confirm with the new preview token from the same connection. CLI and script requests still need their existing media permissions.

In a [trusted script](automation.md), invoke `velto.pack_project` or `velto.collect_project` alone with `actions.invoke`, `project.read`, `media.read`, `plugins.read`, `files.read` and `files.write`. Read `collection` on the completed job and confirm in a separate run. These grants do not expand the engine's media directories.

On the verified desktop, read `result.package` from `get` or `sync` for `path`, `media_mode`, `dirty`, `error` and `links`. Substitute the current workspace revision and the exact relative link path. Wait for the repair reply and use its `result.revision` for the save. Here the managed draft advances from 3 to 4.

```jsonl
{"op":"relink_media_link","revision":3,"path":"Media/0001-voice.wav","source":"D:/Takes/voice.wav"}
{"op":"save_package","revision":4,"message":"Relink voice recording"}
```

Check for `saved: true` and use the returned `revision` for the next edit. In managed sessions Owners have `save` by default and Editors need an explicit grant. Contributors use proposals. The changes must fit the current grant. Publishing media files or a link manifest also requires `files` and unrestricted track access. Once the package has a persistent ID, a clean `save_package` verifies the original without rewriting it in both managed and direct sessions. Saving cannot override a conflict or repair a media error.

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
