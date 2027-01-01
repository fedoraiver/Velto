# Change pitch and timing independently

English | [中文](media-stretch.zh.md)

Select a media placement in Arrangement. In **Inspector**, open **Media clip**. Choose an edit and click **Apply**. You can edit an offline reference. For playback or export, first use **Prepare** on the source. Preparation applies to every placement of that source in the session and leaves the project and undo history unchanged.

## Adjust duration, landmarks and pitch

1. On a two-second source interval, set **Stretch ratio** to 1.5. The output lasts three seconds at the original pitch.
2. In **Warp anchors**, set the source time to 1 second and the local time to 2 seconds. The first half of the source now takes two seconds and the second half takes one. Both distances start at the playback edge, including in reverse.
3. Set **Pitch** to −3 semitones. The landmark stays at 2 seconds and the duration stays at three seconds. A shared pitch curve overrides the base pitch during its active project beats.

Pitch accepts fractional semitones from −48 to +48. For each segment, divide the output duration by the source duration. The ratio must be between 1/16 and 16. Anchors must increase on both axes. Gain, envelopes and fades follow output time. [Onset markers](media-transients.md) follow the static clip direction even when a curve reverses playback.

## Check a placement from a client

Use the placement UID from a `clips` query. The [Warp example](../examples/javascript/media.mjs) previews `edit_clip` changes for `stretch_ratio`, `pitch_semitones` and `warp_edit`. Check the preview. Submit the edits in one `transaction` at the same revision to get one undo step. If the revision changes, read the placement and preview again. Editing the project requires write access and leaves the original file intact.

- For valid media placements, `unsupported_processing` is `[]` for these edits. MIDI clips return `null`. Check `output_seconds` for the resulting duration and query `media.prepared` separately.
- Native preview and export share the same processor. If the source is offline, preview skips the placement and reports a warning. An export needing that source fails before the job starts. Prepare the source with the required file access and retry.
- Long processed ranges use the existing streaming window. A seek rebuilds alignment from a clip-relative boundary. Extreme ratios and closely spaced attacks can affect sound quality. Source peaks show the original material.

## ARA bindings

A [bound clip](../protocol/src/media/ara.rs) requires forward playback at original speed, with no pitch edits, Warp points, pitch curves or reverse curves. Bypass retains these constraints. Remove the binding before making those edits.

When ARA is enabled, the authorized renderer supplies the samples. Velto prepares a separate gain and fade lane. A missing or mismatched renderer leaves the clip silent in preview with a warning and blocks the affected export. Offline processing requires a saved ARA document, matching frozen media and fresh approval. Each output can include at most one enabled ARA clip. This build keeps [ARA on Apple silicon](macos-ara.md) disabled.
