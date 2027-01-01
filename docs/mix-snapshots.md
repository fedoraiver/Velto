# Mix snapshots

English | [中文](mix-snapshots.zh.md)

[User guide](guide.md) · [Mixer canvas and module networks](mixer-network.md)

Save two balances for the same arrangement, then compare them before switching. Each snapshot stores the base gain, pan, mute and solo of the tracks and buses you choose. Automation can still override the base values. Routing, sends, plug-ins, media, clips, master gain and the playhead stay unchanged. Changing solo can affect which other tracks you hear.

## Compare and recall in the mixer

1. In **Mixer**, open **Mix snapshots**. When space is limited, the button reads **A/B**. Choose **Save current mix…**, enter a name and leave at least one track checked. All tracks start checked. Choose **Save**.
2. Adjust the controls and save another snapshot. The mixer shows each name alongside its ID so you can distinguish snapshots with the same name.
3. Select a snapshot. **Current → saved** shows the differences without changing the project. Missing or replaced tracks appear first, followed by changed tracks. Hover over a truncated row to see all its values.
4. Choose **Recall mix** to apply all changes together. One undo restores the previous balance. If the controls already match, the button is disabled. A no-op request preserves the revision and redo history.

**Rename** changes only the name. To remove a snapshot, choose **Delete**, then **Confirm deletion**. The current mix stays in place. A new revision dismisses an unfinished form. Save the project package to keep your changes when you reopen it.

## Track identity and recovery

The engine assigns a track a `mix_uid` when it first appears in a snapshot. Moving or renaming a track keeps that identity. A duplicate gets its own identity when captured. Removing a snapshot leaves existing track identities in place.

Recall checks both the track ID and `mix_uid` for every saved row. If any track is missing or its ID now belongs to a different track, the whole recall is blocked. You can still inspect, rename or delete the snapshot. Undo the track deletion if possible, or save a new snapshot with the intended tracks. Tracks added later stay outside the original snapshot.

## Public operation

Read `document.revision` and `document.project` with `get`. Check `document.error` before editing. The project omits `mix_snapshots` when empty. Each entry has `id`, `name` and `tracks`. Each saved row has `track`, `mix_uid`, `gain_db`, `pan`, `mute` and `solo`.

Send `edit_mix_snapshot` with the current `revision`, an `action` and a snapshot `id`. In a managed session, all four actions require global `edit` and `structure` access. The built-in action is `velto.edit_mix_snapshot`. Scripts need `project.write` to edit and `project.read` to inspect snapshots in the project context.

| Action | Arguments and result |
| --- | --- |
| `save` | Choose an unused ID and supply `name`. Omit `tracks` for all tracks or supply distinct existing track IDs. The engine captures the values in project order. |
| `rename` | Supply a new `name` for an existing ID. |
| `recall` | Use an existing ID. The stored selection determines the scope. |
| `delete` | Use an existing ID to remove the snapshot. |

For example, at revision 42, preview a snapshot of just the track with ID `keys`.

```json
{"op":"preview_transaction","revision":42,"edits":[{"op":"edit_mix_snapshot","action":"save","id":"verse","name":"Quiet verse","tracks":["keys"]}]}
```

To commit the same batch, change `op` at the top level to `transaction`. Pass the revision only at the top level. A changed batch adds one undo step. A stale revision or an external source change returns `conflict`. Read the document again and review the differences before retrying. Invalid arguments or a mismatched track identity return `invalid` without committing earlier edits in the batch.

## Project text

A project can contain up to 128 snapshots. Each snapshot needs a unique identifier and 1 to 1024 saved tracks. Give it a nonblank name on one line. The name can contain up to 256 UTF-8 bytes and must have no control characters. The count after the ID specifies how many `mix_track` rows follow. Each row repeats the snapshot ID and gives the track ID, mix UID, gain in dB (−90 to +12), pan (−1 to 1), mute and solo. The two switches cannot both be true.

```text
track keys "Keys"
  mix_uid mix_1
  gain -4
end
mix_snapshot verse 1 "Quiet verse"
  mix_track verse keys mix_1 -9 0 false false
```

Here, recall moves the gain from −4 to −9 dB. Keep `mix_uid` unique across live tracks. Within each snapshot, use each track ID and mix UID once. Leave identity allocation to the engine when creating or copying tracks.
