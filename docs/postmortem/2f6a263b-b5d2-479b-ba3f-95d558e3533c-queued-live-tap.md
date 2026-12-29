# A queued key release could erase a short note before the host saw it

English | [中文](2f6a263b-b5d2-479b-ba3f-95d558e3533c-queued-live-tap.zh.md)

## Trigger and cause

A press and a normal key release can both reach `Voices::begin_block` before the first fragment. The release sets a finite end for the voice. Before `6d693f2`, [`Midi::live_note`](../../engine/src/audio/graph/hosted.rs) accepted only voices with `end == u64::MAX`. The host could miss the entire tap even though the queue delivered both events.

## Preserve the first attack

In `6d693f2`, [the input queue](../../engine/src/audio/live/input.rs) marks each new voice `fresh` and distinguishes a normal lift from forced cancellation. [The voice consumer](../../engine/src/audio/live.rs) preserves the pending attack on a lift and clears it on panic or disconnect. It clears `fresh` after the first fragment. The host accepts a fresh voice even with a finite end. On the next fragment, `Midi::finish` emits the matching Note Off even when transport is stopped.

## Static verification and limits

The source and assertions agree on two boundaries. `queued_tap_preserves_the_attack_only_for_a_normal_release` checks that both events are consumed and that only the normal lift preserves `fresh`. At 48 kHz both paths set the end to frame 576. `short_live_tap_reaches_host_once_and_releases_on_next_fragment` expects one Note On, one Note Off and then no event over three 128-frame fragments. Both events use offset zero, the same ID, channel and key.

Neither test ran in this review. The event sequence alone cannot establish the cause of the reported MODO BASS behavior. See also [premature foreground output closure](47e980c7-58cb-446f-9425-ca4afacd4aa0-foreground-output-tail.md) and [VST3 reset event capacity](5622bfa1-4e83-4540-9a8f-57d92faf7820-vst3-reset-capacity.md).
