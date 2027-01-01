# A queued key release could erase a short note before the host saw it

English | [中文](2f6a263b-b5d2-479b-ba3f-95d558e3533c-queued-live-tap.zh.md)

## Trigger and cause

A press and a normal key release can both reach `Voices::begin_block` before the first fragment. The release sets a finite end for the voice. Before `6d693f2`, [`Midi::live_note`](../../engine/src/audio/graph/hosted.rs) accepted only voices with `end == u64::MAX`. The host could miss the entire tap even though the queue delivered both events.

## Preserve the first attack

In `6d693f2`, [the input queue](../../engine/src/audio/live/input.rs) marks each new voice `fresh` and distinguishes a normal lift from forced cancellation. [The voice consumer](../../engine/src/audio/live.rs) preserves the pending attack on a lift and clears it on panic or disconnect. It clears `fresh` after the first fragment. The host accepts a fresh voice even with a finite end. On the next fragment, `Midi::finish` emits the matching Note Off even when transport is stopped.

## Cancellation and slot reuse

[Cancelling a timed note](9ba8904e-e33d-4d71-8473-d7059c312531-timed-note-deadlines.md) exposed a second path. Clearing `fresh` suppressed the host attack but left a 12 ms release for the built-in instrument, even when the voice had never started. A forced stop now removes a fresh voice. A normal lift or a stop after the first fragment keeps the release envelope.

A normal lift also frees the producer’s slot before the consumer necessarily sees the tap. Starting another note in that slot could overwrite the tap. The producer uses each start’s position in the event queue to prefer a free slot without a pending attack. Cancelling a hold clears its marker. If every free slot has a pending attack, a released slot can still be reused. The limit remains 64 voices.

## Verification and limits

The [queue tests](../../engine/src/audio/live/input.rs) reproduced the leftover voice and the overwritten tap before the fix. At 48 kHz, `queued_tap_preserves_the_attack_only_for_a_normal_release` checks that a lift leaves the first 576 frames available and cancellation leaves no voice. `forced_release_preserves_the_tail_after_the_first_fragment` models an age of 128 frames and checks the end at frame 704. The adjacent tap and busy queue cases cover cancelling the next press, retained holds and counter wrap.

The [host event test](../../engine/src/audio/graph/hosted.rs) `short_live_tap_reaches_host_once_and_releases_on_next_fragment` expects one Note On, one Note Off and then no event over three 128-frame fragments. Both events use offset zero, the same ID, channel and key.

The queue and host event tests passed on Windows without running a plug-in or rendering audio. The event sequence alone cannot establish the cause of the reported MODO BASS behavior. See also [premature foreground output closure](47e980c7-58cb-446f-9425-ca4afacd4aa0-foreground-output-tail.md) and [VST3 reset event capacity](5622bfa1-4e83-4540-9a8f-57d92faf7820-vst3-reset-capacity.md).
