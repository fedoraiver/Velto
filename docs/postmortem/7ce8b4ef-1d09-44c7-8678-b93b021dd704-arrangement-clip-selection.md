# Moving clips selected across tracks

English | [中文](7ce8b4ef-1d09-44c7-8678-b93b021dd704-arrangement-clip-selection.zh.md)

## Symptom and cause

Dragging a box across three tracks selected Echo, Mist and Skip in the action context, but only the focused clip could show a selection outline. Dragging Echo moved it alone. The [Arrangement painter](../../ui/src/arrangement.rs) read the engine's single focus. The drag handler cleared the local selection and projected only the placement under the pointer.

## What changed

The [selection](../../ui/src/arrangement/marquee.rs) records overlapping placements separately from the note occurrences inside the beat range. A clip can be selected even when it contains no notes. A Shift box adds placements and a Shift click toggles one. A disjoint selection supplies no continuous time range to editing commands.

**Updated requirement.** Remove the box and its fill on the release frame. Keep each selected clip highlighted after the pointer leaves, including during track reordering.

The [drag handler](../../ui/src/arrangement/clip_drag.rs) snaps the grabbed clip once, limits the beat and track offsets for the entire group and projects the same placements for drawing and hit testing. A group move or copy submits one transaction addressed by placement UID. Rejection or lost focus restores the old positions. An unrelated revision invalidates the stored indices.

## Verification

The [pointer regressions](../../ui/src/arrangement/tests/clip_marquee.rs) check the release frame, dragging from each member, track and time limits, copies, Shift, cancellation and delayed replies. The [engine regression](../../engine/src/edit/range_tests.rs) checks a rejected final edit, a same-name bystander and one undo against the original project text.

The isolated move, rollback and undo test passed on Windows and macOS. On both systems the first release check matched unrelated wide rectangles. After restricting it to the dragged beats and rows, macOS passed the release, pointer exit and group drag checks. Native pointer input and playback remain untested.
