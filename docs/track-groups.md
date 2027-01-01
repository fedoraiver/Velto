# Track edit groups

English | [中文](track-groups.zh.md)

Use a track group to move several faders together while keeping their level differences. Each track keeps its own output, inserts and sends. Grouping leaves audio routing and current control values unchanged.

## Create and change a group

1. In Arrangement, drag a range across the tracks you want. Right-click a track header inside that range and choose **Create track group**. Without a range, only the clicked track starts checked.
2. Check at least two members. The list shows names and track IDs so you can distinguish tracks with the same name. A track in another group is unavailable. Keep the suggested group ID or enter a [valid ID](guide.md) that no other track group in this project uses.
3. Under **Linked controls**, choose which edits to share and click **Create track group**. Gain, pan, mute and solo start checked. Color starts unchecked. The dialog discards a draft if the project revision changes before you apply it.

Right-click a member and choose **Edit track group** to change membership or links. **Pause linking** keeps both lists. **Resume linking** applies links to future edits without aligning current values. **Unlink all** clears the control list when you apply the change. **Ungroup tracks** removes the group and keeps every track.

Renaming or moving a track preserves membership. A duplicate starts outside the group. Deleting a member removes it from the list. The group dissolves if fewer than two tracks remain. When you edit a MIDI clip, the piano roll uses the other members as reference tracks by default. This also applies when you pause or clear the links. A manual reference selection takes precedence, even when you clear it.

## What follows an edit

| Control | Effect of an active link |
| --- | --- |
| Gain | Raising one track from −10 to −8 dB raises another from −6 to −4 dB. All results must stay within −90 to +12 dB. |
| Pan | Moving one track from −0.25 to 0 adds 0.25 to each other member. All results must stay within −1 to 1. |
| Color | Updating the track color copies the requested `#RRGGBB` value. |
| Mute and solo | Each link copies the requested switch value, even if the clicked track already has that value. Turning either switch on clears the other on each affected track. Turning both on together is invalid. |

A multi-track mute or solo action toggles each linked group once. The first selected member in project order determines the new value. When sending a relative adjustment, write the new base value to one member per group. Explicit transaction edits run in order against the preceding result. Recording an automation point with `record_at` affects only its target.

One edit or committed transaction creates one undo step when the text changes. If any linked value would exceed its range, the entire edit fails. Reduce the change or pause linking and try again.

## Project text and commands

A top-level declaration can precede the tracks. After the group ID, use `active` or `paused`, a comma-separated list of distinct links without spaces or `none`, then at least two distinct track IDs. Each track can belong to one group. A project can have at most 512 groups. Each declaration fits on one line of at most 16 KiB.

```text
track_group pair active gain,pan,mute,solo keys pad
```

The example creates the group at revision 42. The tracks with IDs `keys` and `pad` must both be ungrouped. Read the current revision from `get` before writing.

```json
{"op":"edit_track","revision":42,"action":"group","group":{"action":"create","id":"pair","tracks":["keys","pad"],"links":["gain","pan","mute","solo"]}}
```

- Use only `group` with the outer `action:"group"`. For the inner `action:"update"`, send the ID and at least one of `tracks`, `links` or `paused`. Lists replace their previous contents. An empty `links` list clears all links. For `action:"delete"`, supply only the ID and action.
- Read `document.project.track_groups` in the `get` result. The field is omitted when empty. A `query` on `tracks` returns `track_group` as an ID or `null`. Use `{"op":"query","entity":"tracks","filter":{"track_group":"pair"},"fields":["id","name"]}` to list the members in project order.
- Use `set_track` or `set_parameter` for base values and `edit_track` with `action:"update"` for color. In `preview_transaction` and `transaction`, put the revision on the outer request only. A Python [script](automation.md) can call `tx.edit_track_group("update", "pair", paused=True)` inside a transaction. Reading the project requires `project.read` and proposing writes requires `project.write`.
- In a [managed session](collaboration.md), changing the definition requires project-wide structure access. Direct writes require edit rights covering every linked target. Setting solo, or clearing it implicitly through mute, requires project-wide access. If permissions or dependencies have changed, read the latest state and preview the intended edits again.
