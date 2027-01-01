# Locate missing media in one batch

English | [中文](batch-relink.zh.md)

## Review the matches

In **Browser**, open **Media** and choose **Locate missing media…**. Enter or pick an absolute folder inside a startup `--media-dir` grant. Choose **Verify and preview**. Searching reads metadata and file bytes without preparing audio, writing the project or adding history. **Cancel** discards the search. Changing the folder does not add a grant.

- **Content verified** means the file matches a known SHA-256 fingerprint and any pinned byte count. A complete search preselects a unique verified match. Review it before confirming.
- **Multiple matches** and **Name only** start at **Skip**. Inspect the paths, byte counts and fingerprints before choosing. A filename alone cannot override a known fingerprint. Narrow the folder if the search reached a limit.
- All IDs sharing a package link must use the same choice. The change also affects retained versions of that member. A binding to ARA protects the entire link. Embedded members cannot be replaced from the search.

Choose **Confirm relink** to apply the selected rows in one undo step. Repair package links separately from loose references. The engine rechecks the revision, working files and grants. It also verifies each selected file's size and fingerprint. Run the preview again if an original returns, a candidate changes or a competing file appears. If the engine cannot roll back the changes, it leaves backups in a private `.velto-relink-` directory. Keep that directory for recovery.

## Use the same connection

Keep a persistent connection for all four commands. A managed session requires the verified desktop with project-wide `files` access. To apply changes, you also need `edit` and `structure`. The commands cannot run inside a transaction. Automation actions require `media.read`, `project.read`, `files.read` and `actions.invoke`. An action that applies changes also needs `project.write` and `files.write`.

Use the actual revision, authorized directory, returned ticket, media IDs and candidate numbers in place of the examples below.

```json
{"op":"preview_media_relink","revision":42,"directory":"/Media/Recovered"}
```

While `state` is `searching`, poll for progress. A `ready` reply contains `items`, numbered `candidates`, `limited` and `skipped`. Only the initiating connection sees its current `media_relink_preview_id` in `get` and `sync`. Discard the review when the ID changes or becomes null. A disconnect, grant change, checkout replacement, revision change or the 120-second deadline invalidates the preview.

```json
{"op":"poll_media_relink","preview_id":"returned-ticket"}
```

Send one of the following requests. In `choices`, map each selected ID to its one-based candidate number. Omit skipped IDs. The engine resolves paths from the search. A successful apply returns the new `revision` and `status`. A successful cancellation returns `state` set to `cancelled`.

```json
{"op":"apply_media_relink","revision":42,"preview_id":"returned-ticket","choices":{"voice":1,"voice_copy":1}}
```

```json
{"op":"cancel_media_relink","preview_id":"returned-ticket"}
```

## Limits and history

One search covers up to 128 missing link members or individual loose references. The engine checks up to 4,096 directory entries, eight levels below the selected folder, 256 WAV or AIFF files, 256 MiB per file and 512 MiB in total. It budgets 1 MiB for queued and candidate paths. It skips aliases and private package storage.

Use the usual [workspace history](guide.md) to undo or redo. Link repair needs the same member identities and verified originals. Its undo data stays in this session. A rebuilt working copy drops link steps it cannot verify and keeps unrelated text edits. Choose **Save** in the **File** menu to write pending package changes. The original media files are never rewritten.
