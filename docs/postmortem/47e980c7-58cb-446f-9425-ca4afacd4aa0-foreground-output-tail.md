# Foreground output could close before the last live note finished

English | [中文](47e980c7-58cb-446f-9425-ca4afacd4aa0-foreground-output-tail.zh.md)

## Trigger and cause

With transport stopped, sustain off and no other realtime work, releasing the last key clears the control thread’s held notes immediately. Before `6d693f2`, [`Session::release_idle_realtime`](../../engine/src/session/realtime.rs) could then close the stream. A press and release could still be waiting between callback reports, or the callback could have consumed both events while delayed audio and the instrument tail remained.

## Wait for the callback

In `6d693f2`, [`Input::publish`](../../engine/src/audio/live/input.rs) counts queued events and [`Voices::begin_block`](../../engine/src/audio/live.rs) counts events consumed. [`Device::write`](../../engine/src/audio.rs) reports the consumed count with activity after mixing. `Report::draining` keeps the stream open while the counts differ or the report still shows playback, live activity or a remaining `live_tail`. This covers the output latency and the host tail budget.

The extra wait applies only to a foreground session with an output stream. An explicit handoff to background or sleeping mode bypasses this wait. A queue without an output endpoint has no stream to retain.

## Static verification and limits

Tracing `idle_output_waits_for_the_last_live_event_and_its_tail` in [the audio tests](../../engine/src/audio.rs) confirms the predicate at each transition. An idle report with zero events permits closure. Publishing two events makes that report stale. A report acknowledging both still blocks closure while active. Once inactive with the same count, it permits closure again.

This review did not run the test or measure stream shutdown or audible decay. The predicate cannot establish the cause of the reported MODO BASS behavior. See also [a lost short note](2f6a263b-b5d2-479b-ba3f-95d558e3533c-queued-live-tap.md) and [VST3 reset event capacity](5622bfa1-4e83-4540-9a8f-57d92faf7820-vst3-reset-capacity.md).
