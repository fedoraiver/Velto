# Headless studio checks and frame timings

English | [中文](gui-benchmark.zh.md)

The [runner](../tools/gui_benchmark.py) drives the actual studio in memory. It uses a generated document and fresh settings. It opens no native window, captures no screen and starts no engine, network worker, device or playback. Commands stay in the test process. Nothing is saved to a project, undo history or desktop preferences.

## Run the experiments

Use Python 3.10 or later, Git and the workspace Rust toolchain with the locked UI dependencies cached locally. From the repository root, run the first command for visual checks alone. For a comparison, run the second command before changing the UI and the third afterwards on the same machine. Describe the actual machine load in `--conditions`.

```powershell
python .\tools\gui_benchmark.py --check-only
python .\tools\gui_benchmark.py --conditions "Other builds active" --output .\target\before.json
python .\tools\gui_benchmark.py --conditions "Other builds active" --baseline .\target\before.json --output .\target\after.json
python -m unittest discover -s tools -p test_gui_benchmark.py
```

The runner builds only the `velto-ui` test binary with Cargo's test profile, `--offline --locked -j 1` and a worktree-local build and target directory under `target/gui-benchmark/`. The first build can take several minutes. It selects the executable from that Cargo invocation and checks each ignored test by exact name. Relative paths follow the caller's directory. Default reports go to `target/gui-acceptance.json` for checks alone and `target/gui-benchmark.json` for the full experiment. Keep baseline and output paths separate.

## Inspect the synthetic frames

The [checks](../ui/src/gui_benchmark/acceptance.rs) enable AccessKit. In both English and Simplified Chinese they exercise 780 × 540 points at 1×, 1360 × 850 at 1×, 1.25× and 2×, and 1920 × 1080 at 2×. Scale is the native pixel count per logical point. They locate the piano roll tab by its localized label and button role, check the painted label against its accessible bounds, request focus, activate it and verify panel focus.

The detached case moves the piano roll to a simulated 640 × 420 viewport at 2× beside a main viewport at 1×. The checks transfer focus, activate **Always on top** through AccessKit and inspect the window level command. A fresh studio loads only the serialized desktop. The test checks the pin, size, negative horizontal position and empty key bindings after the restart. It then switches the detached viewport to 1.25×, unpins it, returns to 2× and activates **Dock**. Only the main view should remain, with the piano roll focused.

Use `snapshots` to review output without taking screenshots. Each entry includes text bounds in points, glyph availability for the sampled labels, AccessKit node and button counts, counts and bounds of unnamed buttons, primitive count and a mesh hash. The hash covers clip rectangles, texture IDs, indices, vertex positions, colors and texture coordinates. Compare on the same Rust toolchain with the same fonts. The hash excludes texture pixels. A missing glyph warning means the localized text needs another check with a suitable system font. These probes cover selected controls. Native window placement, screen readers, pixel appearance and the accessibility of every control need separate verification.

## Measure the three gestures

The [driver](../ui/src/gui_benchmark.rs) generates 24 tracks with 12 clips per track and 64 notes per clip, for 18,432 note occurrences with separate source and instance IDs. Each case starts with a fresh English studio at 1360 × 850 points and 1× with AccessKit disabled. The simulated clock advances by 1/60 second per frame without waiting for real time.

| Case | Simulated input and evidence |
| --- | --- |
| `arrangement/scroll` | A wheel event moves content by 32 points per input, reversing every ten inputs. The track under the pointer changes. |
| `piano/zoom` | Zoom by 1.1 or its reciprocal about a fixed pointer near C4, reversing every ten inputs. The piano roll reports a changed zoom. |
| `arrangement/drag` | Hold the primary button over a clip and move back and forth. The grabbing cursor appears. Release produces one revision-checked clip update, which the test inspects and discards. |

After setup, the runner discards `--warmups` gesture frames (default 10, minimum 1) and records `--samples` frames (default 51, minimum 20). Each frame has two wall-clock intervals measured with Rust's `Instant`. The `ui` interval covers `Context::run_ui` including `Studio::draw`. The `tessellation` interval covers `Context::tessellate` on the CPU. Setup, input creation, the initial press, final release, resource counts and report serialization are outside the intervals. There is no GPU submission, pixel rendering, presentation or frame pacing measurement.

## Compare reports

The report follows the [non-audio benchmark](performance.md) conventions. Each case stores one frame per sample in `batch_ns`. The table displays milliseconds, median and nearest-rank p95 for each stage separately. `resources` holds per-gesture minima and maxima for shapes, clipped primitives, vertices, indices, mesh bytes, managed texture count and bytes, and texture IDs updated per frame. These are egui counters. They exclude process memory and GPU allocation measurements.

Use the same mode, driver, test profile, input sizes, warmup count and sample count. Incompatible methods or case sets stop comparison. Environment differences produce a warning. Review `comparison.changed_snapshots` for changed fields, `peak_delta` for signed differences in resource maxima and `cases` for signed timing percentages. A positive time delta means a longer interval. Changes require interpretation, especially after intentional theme edits. Repeat measurements under comparable load before drawing performance conclusions.

## Initial baseline

The [sample report](gui-benchmark-sample.json) was collected on Windows x64 with Rust 1.100.1 and the unoptimized test profile. The studio code was at `811b214` with the experiment still uncommitted. Other Rust builds were active. Each gesture had 10 warmup frames and 51 timed frames. For example, scrolling took a median of 92.05 ms to build the UI and 90.10 ms to tessellate. This run documents the workload under contention. Record a new baseline on a quiet machine before judging a change.

All sampled labels had glyphs on this machine. Each of the ten main viewport snapshots contained one button without an AccessKit label among 45 buttons. Neither detached viewport snapshot had an unnamed button. Inspect those counts alongside the label and mesh changes when reviewing a new design.

## Dense arrangement thumbnails

The [comparison report](gui-benchmark-dense.json) uses the studio at `77fd5f5` before and after the thumbnail changes. Both runs used the same expanded viewport checks, 10 warmups and 51 samples per gesture on Windows x64 with Rust 1.100.1. The test profile was unoptimized. The checks and implementation were still uncommitted.

For clips with at least 16 notes and at most two physical pixels per note on average, the [thumbnail painter](../ui/src/arrangement/previews.rs) merges overlapping marks of the same pitch into a clipped mesh. It caches at most 512 placements and 32,768 quads. A new document clears the cache. Zooming in restores individual marks. The piano roll always uses the original notes.

| Gesture | Peak shapes before → after | Peak vertices before → after | Peak mesh bytes before → after |
| --- | --- | --- | --- |
| Arrangement scroll | 7,161 → 1,089 | 60,586 → 44,966 | 2,183,564 → 1,443,140 |
| Piano roll zoom | 6,374 → 1,070 | 58,466 → 41,762 | 2,107,780 → 1,357,252 |
| Clip drag | 6,379 → 1,075 | 58,694 → 41,990 | 2,116,268 → 1,365,740 |

A second run with the changes reproduced all resource counts and snapshots. All 12 snapshots had glyphs for the sampled labels and zero unnamed buttons. Only the mesh hashes changed in the two languages at 780 × 540 and at 1360 × 850 with 1× and 1.25× scaling.

Other builds were active. Median UI and tessellation times for scrolling fell from 14.93 and 13.55 ms to 10.32 and 5.79 ms. For dragging, p95 rose from 26.95 and 21.53 ms to 38.63 and 37.99 ms, then fell to 9.13 and 5.67 ms on the repeat. Treat these timings as observations under variable load.

Separate [playhead tests](../ui/src/playhead.rs) supply synthetic timestamps and positions across a tempo ramp, a meter change, seeks and loop boundaries. They check both canvas markers without opening a connection. Interpolation ends at the latest observation and skips gaps above 120 ms. The timing experiment keeps transport stopped.
