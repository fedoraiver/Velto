# Keep Mixer controls usable after arranging channels

English | [中文](b0aa9e54-0fe5-4bf0-a1d5-ac19ca047c19-adaptive-mixer-layout.zh.md)

## Report and requirement change

The reported layout was a tall column with overlapping cables and barely visible controls. The old layout assigned one column to every routing depth and immediately fitted the whole result. Many tracks routed directly to Master shared the same depth. Auxiliary sends could also add ranks unrelated to the main output.

The user wanted each group to wrap independently. [Layout selection](../../ui/src/panels/mixer/board/arrange.rs) uses the main destinations and keeps multi-output and network split branches upstream. Ordinary sends and sidechains influence proximity. A shared return follows the median sender group. [Packing](../../ui/src/panels/mixer/board/arrange/pack.rs) measures expanded and folded cards. The first version compared candidate rows against the viewport. Scoring estimates crossings from endpoints and samples pairs on dense boards. The [cable router](9bac53d5-59ca-43a6-a759-3b6d1d7efb3b-mixer-cable-picking.md) handles individual obstacles.

## Integration and verification

An early 100-channel check could not find **Sends and inserts**. The proposed 80% minimum fell below the 88% threshold in [the channel controls](../../ui/src/panels/mixer.rs). The [camera](../../ui/src/panels/mixer/canvas.rs) now settles between 90% and 100% after arranging. **Fit all** remains an explicit overview. Only final card positions and folds persist on the desktop.

[Layout tests](../../ui/src/panels/mixer/board/tests.rs) cover up to 257 direct inputs, 9/6/3 groups, interleaved returns, sidechains, splits, folds, multiple viewport shapes and repeated placement. [Toolbar tests](../../ui/src/panels/mixer/tests/arranged_cables.rs) check visible controls, explicit fit, single-row restoration and an unchanged project. All seven layout tests and both combined toolbar tests passed with synthetic documents. Real projects and graphics performance remain unverified.

## Compact layout across viewports

**Requirement change.** A wide, shallow panel could make **Auto arrange** look like **Single row**. The layout now targets a compact square around the actual cards. The camera decides how much of that layout is visible. The [five-input regression](../../ui/src/panels/mixer/board/tests.rs) places two 196 × 396 cards above three, with Master centered on the right. It checks both aspect ratio and occupied area so empty margins cannot satisfy the test.

[Layout selection](../../ui/src/panels/mixer/board/arrange.rs) compares up to eight proposals. It removes duplicates and weights footprint, hierarchy and estimated wiring at 35%, 30% and 35%. Each sender counts once when locating a shared return. Both group orders keep that return beside the median sending bus. The [router](../../ui/src/patchbay/nodes/ports.rs) samples up to 48 paths for each of the two best proposals. It skips the second if its best possible score cannot win, then reuses the winning sample while routing the remaining cables.

All 10 layout and 23 Mixer interface tests passed. The [toolbar checks](../../ui/src/panels/mixer/tests/arranged_cables.rs) compared positions at 2600 × 480 and 1220 × 1800, checked explicit **Fit all** and restored **Single row** without editing the project.

The same file contains `auto_arrange_click_to_first_layout_ms`. These are medians from five separate runs on Windows x64 at `b18e3b20` with the local numeric editor fix. The unoptimized headless egui test uses a 1440 × 800 view, consecutive synthetic press and release events and no animation.

| Synthetic layout | Release to first frame (ms) | Press to first frame (ms) | Next frame (ms) |
| --- | ---: | ---: | ---: |
| 5 direct tracks | 6.1 | 12.0 | 5.6 |
| 36 direct tracks | 58.0 | 64.2 | 13.3 |
| 128 direct tracks | 68.9 | 77.6 | 15.7 |
| 72 inputs, 6 nested buses | 67.8 | 76.0 | 18.1 |
| 48 inputs, 8 buses, 336 sends including sidechains | 93.6 | 104.4 | 22.4 |
| 96 inputs, 6 buses, some inputs folded | 69.3 | 75.0 | 15.6 |

The first frame includes layout, cable geometry, controls and paint commands. The next frame reuses the routes. These measurements exclude user dwell time and GPU presentation. They establish no speedup or latency guarantee for release builds or real projects.
