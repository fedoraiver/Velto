# Audio clips can appear empty in Arrangement

English | [中文](4af5fb3e-32d3-460e-9a7c-8d2fdd714b99-blank-clip-waveforms.zh.md)

## Symptoms and cause

Fitting a long project into Arrangement could leave a short audio clip blank even with a prepared source. [The track painter](../../ui/src/arrangement.rs) skipped all media content below 12 points wide. At other widths [the waveform cache](../../ui/src/arrangement/waveforms.rs) returned silently while waiting for a page, when a document had diagnostics or when the session supplied no media generation.

## Correction

Reserve at least half the width of short clips for peaks. Keep the width limit on fade and envelope overlays. Request only the visible beats through `read_media_peaks` and draw the signed extrema of the matching placement and source. A pending request, an unprepared source and an unavailable waveform each have an explicit display state. Compact clips use a dash while waiting and a cross when peaks are unavailable. No placeholder opens a file or prepares media.

## Verification and limits

In an isolated three-frame simulation, missing generation and invalid text each produced zero labels before the fix and three afterward. A prepared control made one request and reused its fake peaks. Four [waveform tests](../../ui/src/arrangement/waveforms/tests.rs) passed with stand-in dependencies, covering embedded source identity, compact widths, clipping, scrolling, zoom, stale replies and recovery. This did not verify the user's package, actual decoding or on-screen output.

Related cases include [access changes without an edit](8bc12ae4-6a9f-4b91-ba33-16704d03db97-waveform-grant-changes.md) and [rounding at a cut](672e04c2-db21-402a-98ed-a1074002f642-waveform-cut-roundoff.md).

## Quiet peaks and wide clips

A later screenshot showed a thin band along the center. It did not establish the source level. With synthetic peaks, a linear scale compressed quiet passages to nearly the same height as silence. Using a single response page as the resolution limit also merged columns on wide displays.

[Waveform drawing](../../ui/src/arrangement/waveforms.rs) now applies a fixed signed logarithmic scale to both extrema. Zero stays on the centerline. Scrolling past a loud peak does not rescale its neighbors. Requests follow the visible physical width across pages within the shared 65,536-column budget. Neither gain nor the linear API values change.

The eight [waveform tests](../../ui/src/arrangement/waveforms/tests.rs) inspect painted geometry, gaps, transients across page boundaries, cropping, stale replies and recovery for synthetic ordinary and frozen clips. All eight passed. No file decoding, audio processing or GPU rendering was exercised.
