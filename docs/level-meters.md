# Read and reset Mixer levels

English | [中文](level-meters.zh.md)

## Find an overload

Expand a track, bus or Master in Mixer. Read the figures below the fader. Hover over them for the two RMS values and the full clip count. The stereo bars keep their own [peak hold setting](studio.md).

| Reading | Meaning |
| --- | --- |
| RMS | The louder channel's unweighted RMS in dBFS. Each channel uses up to 300 ms of history, updated about every 10 ms. Startup uses the completed intervals available so far. |
| SP | Highest absolute sample on either channel since reset, in dBFS. |
| TP | Highest sample or interpolated peak on either channel since reset, in dBTP. A value above 0 dBTP can occur with zero clipped frames. |
| Clips | Number of stereo frames with an absolute sample strictly above full scale on at least one channel. Two overloading channels in one frame count once. |

Track and bus meters measure the signal after the fader and pan. Their readings align with output time. Master includes the metronome and master gain before the preview clamp. These readings describe the preview mix. Physical channel mapping and file export can produce different results.

True peak analysis runs in the background. A reading can rise after the last visible block. An asterisk means some frames could not be analyzed. Treat TP as incomplete until you reset that strip and measure again. Sample peaks and clip counts still update. On a folded strip, `! n` shows the count, `TP!` warns of a true peak above full scale and `TP*` warns of incomplete analysis. Hover for details when warnings overlap.

## Reset one strip

Click **Clips … ↺ Reset** or the warning on a folded strip. This clears only its sample peak, true peak, incomplete flag and clip count for everyone in this session. RMS and the live hold marks continue. Stopping clears live levels as output goes idle. Records survive transport changes and track reordering. Removing a track or changing projects drops the corresponding records.

## Read or reset through the API

Read `status.levels` from `get`, `sync` or `status`. Match `project` against the open project ID. Use `master` or look up a stable ID in `tracks`. The [readings](../protocol/src/levels.rs) contain `rms` in left/right order, `sample_peak`, `true_peak`, `true_peak_incomplete` and `clipped_frames`. Amplitudes are linear. Full scale is 1.0, zero is silence and positive values convert with `20 × log10(value)`.

Scripts with `transport.read` can read the same snapshot at `ctx.transport.levels`. Send one of these [commands](../engine/src/api.rs) using your current IDs. Omit `track` to reset Master.

```json
{"op":"reset_levels","project":"demo","track":"drums"}
```

```json
{"op":"reset_levels","project":"demo"}
```

The action `velto.reset_levels` requires `transport.write`. Managed participants need global `transport` access. A stale project returns `conflict`, a missing project or unknown track returns `invalid`, and insufficient permission returns `denied`. Success returns `revision` and `status`. Resetting works with the output closed and leaves project text, revision and undo history unchanged.
