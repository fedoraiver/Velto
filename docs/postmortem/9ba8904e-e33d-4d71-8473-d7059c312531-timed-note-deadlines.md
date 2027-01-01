# Timed MIDI notes started in submission order

English | [中文](9ba8904e-e33d-4d71-8473-d7059c312531-timed-note-deadlines.zh.md)

## Trigger and cause

When one poll covered several deadlines, the control loop visited notes in submission order. A later start could run before an earlier one, or before a release due at the same time. The first poll also reused the admission timestamp, so it could start a note whose entire duration had elapsed while the engine prepared the queue.

## Order the next event for each note

In `450e5690`, the [scheduler](../../engine/src/automation/timed_midi.rs) sorts pending starts and active releases together after admission and again after starts. At the same deadline, releases come first. Within each group, the schedule ID preserves admission order across batches. The first poll reads the clock again. A late start keeps its original end. The scheduler skips a note still pending at its end.

Automatic release uses a normal lift to [preserve a queued short note](2f6a263b-b5d2-479b-ba3f-95d558e3533c-queued-live-tap.md). Using that same lift for cancellation could let a queued attack reach the host. Cancellation now frees a pending reservation or sends a forced stop through the [live input queue](../../engine/src/audio/live/input.rs) for the matching timed schedule.

## Verification and limits

The three [virtual-clock tests](../../engine/src/automation/timed_midi/tests.rs) passed on Windows without opening a MIDI port or audio device. They cover admission and late polling, two reverse-ordered batches of 32 notes, and a release coinciding with new starts of the same pitch. Cancelling one of those starts leaves the other active. The tests inspect the scheduler and live input producer. They do not measure audible timing or ordering relative to hardware input.
