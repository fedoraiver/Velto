# Track versions

English | [中文](track-versions.zh.md)

Use versions to try a different arrangement on one track. For example, keep the verse intact while you shorten a copy of its piano part. Only the active version supplies clips to Arrangement and playback. All versions share the track's mix, routing, inserts, [group membership](track-groups.md) and track automation. Use [mix snapshots](mix-snapshots.md) to compare levels.

## Try an alternative

1. In Arrangement, click the version name or number in the track header. If space is tight, right-click the header and choose **Track versions**.
2. Enter a **Version name** or accept the suggested name. Choose **Copy current version** to start with the same placements or **New empty version** to start from silence. Both commands activate the new version.
3. Choose a row to switch back. Each row shows the number of clips. To rename the current version, enter a name and click **Rename version**.
4. **Delete version** removes the current version and activates the previous row, or the next row if you delete the first. Keep at least one version. Undo restores a deleted version in one step. Redo repeats the change.

Finish recording and thaw the track before changing versions. Repair invalid project text first. If another curve still uses a driver in the version you want to delete, unlink the dependent curve first.

## What a copy shares

A copy has new placement UIDs, curve instance IDs and transform IDs. Links within the copy point to the copied drivers. Media, note patterns and curve shapes remain shared. Edit notes with instance scope to change just one placement. A pattern edit affects all its users, including hidden versions. An ARA copy gets its own modification ID and retains the immutable archive.

An inactive version keeps its resources in use. Switch to that version to select a placement or edit its curve binding. Deleting a version removes its placements and their curve instances. It leaves reusable sources and material referenced elsewhere intact.

Direct clients share a selection. In a [managed session](collaboration.md), each connection remembers its own placement by UID. Only an undo or redo from the connection that made the edit restores its focus. Another connection can undo the project change without inheriting that focus. Disconnecting ends the selection memory.

## Project text and commands

A track without declarations has the implicit version `main`. Once versions are declared, give each a distinct track-local ID and mark exactly one `active`. The maximum is 128 per track. Ordinary placements belong to the active version. On a `clip` or `media_clip` row, `version` names an inactive version. Only an inactive declaration can specify a `selected` local clip ID from that version.

```text
track keys "Keys"
  track_version main inactive "Verse" selected lead
  track_version bridge active "Bridge"
  clip lead 1:1 riff version main
  clip answer 5:1 riff
end
```

The example assumes a declared pattern named `riff` and enough bars for both placements. Read the current revision and track IDs with `get`. In `document.project.tracks`, `clips` holds the active placements and `versions` holds declarations and inactive placements. The latter field is omitted for an implicit version. A `query` on `tracks` returns version IDs, names, active flags and clip counts for declared versions. An empty `versions` list means the implicit `main` version.

```json
{"op":"edit_track_version","revision":42,"track":"keys","action":"activate","version":"main"}
```

| Action | Additional fields |
| --- | --- |
| `create`, `duplicate` | Supply a nonblank single-line `name`. Read the generated version ID from the updated project. |
| `activate`, `delete` | Supply the `version` ID. Deleting an inactive version leaves the active one unchanged. |
| `rename` | Supply `version` and `name`. The ID stays the same. |

Writing requires edit access to the track. Scripts need `project.write`. Put `revision` only on the outer request for `preview_transaction` and `transaction`. A changed edit or committed batch adds one undo step. Activating the current version adds none. Use `undo` or `redo` for the whole step. Managed clients outside the verified desktop should pass the latest `status.undo_id` or `status.redo_id` as `transaction_id`. Selective undo cannot move a version declaration separately from its placements. On a revision or file conflict, reread the project and check the intended IDs before retrying.
