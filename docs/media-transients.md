# Review onsets in a media clip

English | [中文](media-transients.zh.md)

Use onset markers to find attacks in the prepared source and move the playhead. Detection uses the session copy before gain, fades, ARA processing or other effects. It never loads the original file, starts playback or splits a clip.

## Review positions in Arrangement

1. [Prepare the source](guide.md), then open the media clip's context menu and choose **Detect onsets…**. A managed desktop needs the project-wide `files` capability.
2. Adjust **Onset threshold** in dBFS. The first preview starts at −24 dBFS. Lower the threshold to include quieter attacks. The desktop filters the same results locally.
3. Once all pages arrive, click a time to exclude or restore that position. Times are seconds from the clip start. Hover for the project beat, source frame and peak. An attack at the leading edge can appear in the preview but cannot become a slice candidate.
4. Choose **Accept positions** to keep the included candidates locally. Click an accepted time to send `seek`. On a managed desktop this also needs project-wide `transport`. **Clear** removes the markers. None of these steps adds a project undo entry.

**Cancel** stops requesting pages and returns to the previous accepted set if it is still valid. A rejected page, a changed revision or media generation, loss of access or a disconnection clears the results. Start again after access returns. The desktop can review up to 16,384 markers per clip before filtering. Use a shorter clip if the preview exceeds this limit.

## Interpret source positions

Markers follow the cut, static reverse setting, stretch ratio, Warp anchors and project tempo map. When the clip has a reverse automation lane, the warning stays visible in both preview and accepted views. **Markers and seeks use the static direction** even where playback changes direction. For example, a source boundary 0.25 seconds into a one-second forward clip still maps to 0.25 seconds when a lane reverses the entire clip. Processed audio may sound different at that position.

## Read pages from a client

Take `revision` and a non-null `media_generation` from the same `get` or `sync` response. Use the placement UID from a `clips` query. This example requests the first page at −24 dBFS.

```json
{"op":"read_media_transients","revision":7,"media_generation":3,"clip_uid":"keys:intro","threshold_dbfs":-24,"offset_frames":0}
```

- Keep both guards, `clip_uid` and `threshold_dbfs` fixed. The threshold ranges from −72 to 0 dBFS. Pass each non-null `next_offset_frames` as `offset_frames`, even when `markers` is empty. Stop at `null` or cancel by skipping the next request. Each page covers at most 65,536 native frames and can be shorter at low sample rates.
- Each page owns `[offset_frames, end_offset_frames)` measured from the leading edge in the static direction. The source interval `[source_start_frame, source_end_frame)` always runs from low to high. In reverse, the first sample has index `source_end_frame - 1` and starts at boundary `source_end_frame`.
- Each marker gives the absolute boundary `source_frame`, its `source_seconds`, the mapped `local_seconds` and zero-based project `beat`, the attack `peak_dbfs` and an advisory `slice_candidate`. Check `reverse_automation_ignored` on the page before using a beat for navigation.
- On `conflict`, discard all pages and refresh both guards. A missing preparation, an invalid clip or an offset at or beyond the end fails the request. Never combine different source IDs, fingerprints or page sequences.

Trusted Python actions need `project.read`, `media.read` and `files.read` for `ctx.read_media_transients(clip_uid, threshold_dbfs, media_generation=ctx.media_generation, offset_frames=0)`. Queuing `velto.read_media_transients` also requires `actions.invoke`. Run that action separately from edits and other actions, outside preview. Read the page in the completed job's `media` field. The query grants no file access.
