# Headless studio checks and frame timings

English | [中文](gui-benchmark.zh.md)

The [runner](../tools/gui_benchmark.py) runs the studio in memory with a generated document and fresh settings. It opens no native window, captures no screen and starts no engine, network worker, audio device or playback. Commands stay in the test process and leave projects, undo history and desktop preferences unchanged.

## Run the experiments

Use Python 3.10 or later, Git and the workspace Rust toolchain with the locked UI dependencies cached locally. From the repository root, run the first command for visual checks alone. For a comparison, run the second command before changing the UI and the third afterwards on the same machine. Describe the actual machine load in `--conditions`.

```powershell
python .\tools\gui_benchmark.py --check-only
python .\tools\gui_benchmark.py --conditions "Other builds active" --output .\target\before.json
python .\tools\gui_benchmark.py --conditions "Other builds active" --baseline .\target\before.json --output .\target\after.json
python -m unittest discover -s tools -p test_gui_benchmark.py
```

The runner builds only the `velto-gui` test binary in the `velto-ui` package. It uses Cargo's test profile with `--offline --locked -j 1` and keeps intermediate files and executables under `target/gui-benchmark/` in this worktree. The first build can take several minutes. The runner selects the executable from that build and runs each ignored test by exact name. Relative paths start in the caller's directory. By default, the runner writes `target/gui-acceptance.json` for checks alone and `target/gui-benchmark.json` for the full experiment. Keep baseline and output paths separate.

## Inspect the synthetic frames

The [checks](../ui/src/gui_benchmark/acceptance.rs) enable AccessKit. In both English and Simplified Chinese they exercise 780 × 540 points at 1×, 1360 × 850 at 1×, 1.25× and 2×, and 1920 × 1080 at 2×. Scale is the native pixel count per logical point. They locate the piano roll tab by its localized label and button role, check the painted label against its accessible bounds, request focus, activate it and verify panel focus.

The floating panel case keeps the piano roll inside the main viewport. The check moves focus and toggles **Always on top** through AccessKit. A fresh studio restores the saved pin, geometry and empty key bindings at 1.25×. It unpins the panel and activates **Dock** at 2×. The piano roll should have focus, and the entire sequence should use a single viewport.

Use `snapshots` to review output without taking screenshots. Each entry includes text bounds in points, glyph availability for the sampled labels, AccessKit node and button counts, counts and bounds of unnamed buttons, primitive count and a mesh hash. The hash covers clip rectangles, texture IDs, indices, vertex positions, colors and texture coordinates. Compare on the same Rust toolchain with the same fonts. The hash excludes texture pixels. A missing glyph warning means the localized text needs another check with a suitable system font.

## Inspect offscreen pixels

Use a working wgpu adapter and a system font with Simplified Chinese glyphs. The [offscreen check](../ui/src/gui_benchmark/pixels.rs) uses the studio's real egui meshes, font atlas and official icon texture. It enables predictable texture filtering in egui-wgpu, disables dithering and draws into a private texture. The default checks above still run without a graphics adapter.

```powershell
python .\tools\gui_benchmark.py --check-only --pixels --output .\target\studio.json
```

Open `target/studio-pixels/en/` and `target/studio-pixels/zh-CN/` beside the report. In each language inspect the five main views, the restored pinned piano roll at 1.25×, the unpinned window at 2× and a narrow window with a long project title and track name. Check that both names end in an ellipsis, Settings remains legible and the track name stays clear of the timeline. Narrow Inspector and Browser tabs can also show ellipses. The test activates Browser by its full accessible name. Give each run a distinct output stem to keep its PNGs. The floating-panel images include the whole workspace. Compare them only with other full-workspace captures.

Each snapshot records a PNG digest and `pixels.probes`. A second pass hides only the sampled labels. The check compares the same pixels in both passes and reports the 95th percentile of the relative luminance contrast ratios among changed pixels. This samples the stronger strokes of antialiased text. Missing glyphs, unexpected clipping or shortening, no visible ink or a ratio below 4.5 fail the check. Review the saved report and PNGs for details.

This is a regression check on selected text. Font, driver and adapter differences can change the pixels. Native window placement, system compositing, screen readers and accessibility across all controls still need separate checks.

## Measure the three gestures

The [driver](../ui/src/gui_benchmark.rs) generates 24 tracks with 12 clips per track and 64 notes per clip, for 18,432 note occurrences with separate source and instance IDs. Each case starts with a fresh English studio at 1360 × 850 points and 1× with AccessKit disabled. The simulated clock advances by 1/60 second per frame without waiting for real time.

| Case | Simulated input and evidence |
| --- | --- |
| `arrangement/scroll` | A wheel event moves content by 32 points per input, reversing every ten inputs. The track under the pointer changes. |
| `piano/zoom` | Zoom by 1.1 or its reciprocal about a fixed pointer near C4, reversing every ten inputs. The piano roll reports a changed zoom. |
| `arrangement/drag` | Hold the primary button over a clip and move back and forth. The grabbing cursor appears. Release produces one revision-checked clip update, which the test inspects and discards. |

After setup, the runner discards the first `--warmups` gesture frames and records `--samples` frames. The defaults are 10 warmups and 51 samples. Use at least 1 warmup and 20 samples. For each frame, Rust's `Instant` measures two intervals. The `ui` interval covers `Context::run_ui` including `Studio::draw`. The `tessellation` interval covers `Context::tessellate` on the CPU. The runner excludes setup, input creation, the initial press, final release, resource counts and report serialization. It does not measure GPU submission, pixel rendering, presentation or frame pacing.

## Compare reports

The report follows the [non-audio benchmark](performance.md) conventions. Each case stores one frame per sample in `batch_ns`. The table shows the median and nearest-rank 95th percentile (p95) in milliseconds for each stage. For each gesture, `resources` lists the minimum and maximum counts of shapes, clipped primitives, vertices, indices, managed textures and texture IDs updated per frame. It also reports the minimum and maximum bytes for meshes and managed textures. These egui counters exclude process memory and GPU allocations.

Use the same mode, driver, test profile, input sizes, warmup count and sample count. Incompatible methods or case sets stop comparison. Environment differences produce a warning. Review `comparison.changed_snapshots` for changed fields, `peak_delta` for signed differences in resource maxima and `cases` for signed timing percentages. A positive time delta means a longer interval. Changes require interpretation, especially after intentional theme edits. Repeat measurements under comparable load before drawing performance conclusions.

## Initial baseline

The [sample report](gui-benchmark-sample.json) was collected on Windows x64 with Rust 1.100.1 and the unoptimized test profile. The studio code was at `811b214` with the experiment still uncommitted. Other Rust builds were active. Each gesture had 10 warmup frames and 51 timed frames. For example, scrolling took a median of 92.05 ms to build the UI and 90.10 ms to tessellate. This run documents the workload under contention. Record a new baseline on a quiet machine before judging a change.

All sampled labels had glyphs on this machine. Each of the ten main viewport snapshots contained one button without an AccessKit label among 45 buttons. Neither detached viewport snapshot had an unnamed button. Inspect those counts alongside the label and mesh changes when reviewing a new design.

## Dense arrangement thumbnails

The [comparison report](gui-benchmark-dense.json) uses the studio at `77fd5f5` before and after the thumbnail changes. Both runs used the same expanded viewport checks, 10 warmups and 51 samples per gesture on Windows x64 with Rust 1.100.1. The test profile was unoptimized. The checks and implementation were still uncommitted.

For clips with at least 16 notes and at most two physical pixels per note on average, the [thumbnail painter](../ui/src/arrangement/previews.rs) merges overlapping marks of the same pitch into a clipped mesh. It caches at most 512 placements and 32,768 quads. A new document clears the cache. Zooming in restores individual marks. The piano roll always uses the original notes.

| Gesture | Peak shapes before and after | Peak vertices before and after | Peak mesh bytes before and after |
| --- | --- | --- | --- |
| Arrangement scroll | 7,161 to 1,089 | 60,586 to 44,966 | 2,183,564 to 1,443,140 |
| Piano roll zoom | 6,374 to 1,070 | 58,466 to 41,762 | 2,107,780 to 1,357,252 |
| Clip drag | 6,379 to 1,075 | 58,694 to 41,990 | 2,116,268 to 1,365,740 |

A second run with the changes reproduced all resource counts and snapshots. All 12 snapshots had glyphs for the sampled labels and zero unnamed buttons. Only the mesh hashes changed in the two languages at 780 × 540 and at 1360 × 850 with 1× and 1.25× scaling.

Other builds were active. Median UI and tessellation times for scrolling fell from 14.93 and 13.55 ms to 10.32 and 5.79 ms. For dragging, p95 rose from 26.95 and 21.53 ms to 38.63 and 37.99 ms, then fell to 9.13 and 5.67 ms on the repeat. Treat these timings as observations under variable load.

Separate [playhead tests](../ui/src/playhead.rs) supply synthetic timestamps and positions across a tempo ramp, a meter change, seeks and loop boundaries. They check both canvas markers without opening a connection. Interpolation ends at the latest observation and skips gaps above 120 ms. The timing experiment keeps transport stopped.
