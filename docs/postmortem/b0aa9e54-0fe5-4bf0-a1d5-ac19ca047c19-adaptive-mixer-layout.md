# Keep Mixer controls usable after arranging channels

English | [中文](b0aa9e54-0fe5-4bf0-a1d5-ac19ca047c19-adaptive-mixer-layout.zh.md)

## Report and requirement change

The reported layout was a tall column with overlapping cables and barely visible controls. The old layout assigned one column to every routing depth and immediately fitted the whole result. Many tracks going straight to Master had the same depth. Auxiliary sends could also add ranks unrelated to the main output.

The user wanted each group to wrap independently. [Layout selection](../../ui/src/panels/mixer/board/arrange.rs) uses the main destinations and keeps multi-output and network split branches upstream. Ordinary sends and sidechains influence proximity. A shared return follows the median sender group. [Packing](../../ui/src/panels/mixer/board/arrange/pack.rs) measures expanded and folded cards and compares candidate rows against the viewport. Scoring estimates crossings from endpoints and samples pairs on dense boards. The [cable router](9bac53d5-59ca-43a6-a759-3b6d1d7efb3b-mixer-cable-picking.md) handles individual obstacles.

## Integration and verification

An early 100-channel check could not find **Sends and inserts**. The proposed 80% minimum fell below the 88% threshold in [the channel controls](../../ui/src/panels/mixer.rs). The [camera](../../ui/src/panels/mixer/canvas.rs) now settles between 90% and 100% after arranging. **Fit all** remains an explicit overview. Only final card positions and folds persist on the desktop.

[Layout tests](../../ui/src/panels/mixer/board/tests.rs) cover up to 257 direct inputs, 9/6/3 groups, interleaved returns, sidechains, splits, folds, multiple viewport shapes and repeated placement. [Toolbar tests](../../ui/src/panels/mixer/tests/arranged_cables.rs) check visible controls, explicit fit, single-row restoration and an unchanged project. All seven layout tests and both combined toolbar tests passed with synthetic documents. Real projects and graphics performance remain unverified.
