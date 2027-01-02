# Pausing cut sustained notes and replayed their attacks

English | [中文](c52d9426-9e9b-40bd-9762-83b84d6d480c-pause-voice-lifetime.zh.md)

## Trigger and cause

Pause one second into a three-second note. The old transport stopped the sound immediately. Play could bring the same note back at the paused position. Both commands rebuilt the [playback plan](../../engine/src/audio/transport.rs). The replacement lost the running voice and its effects, then reconstructed notes crossing the playhead as if the user had sought to a new position.

The revised requirement separates pausing from cutting sound. Pause holds the arrangement while each sounding voice finishes in real time. Stop still goes back to the beginning. The new [Silence All Sounds action](../studio.md) leaves the playhead, transport state, settings and edit history alone.

## Fix

The [session](../../engine/src/session.rs) requests a pause on the current plan. The [callback](../../engine/src/audio/performance.rs) acknowledges it at a block boundary. An older report cannot restart the transport while that request is pending. The [graph](../../engine/src/audio/graph/transport.rs) freezes the arrangement, including automation, clip reads and the click. It counts down each active occurrence in audio frames and preserves its phase and note ID. The next attack waits for the timeline to reach it. A replacement plan suppresses crossing notes before priming on resume. Explicit seeks and later loop passes can still trigger notes.

A separate requirement added `stop_sounds`. A cut identifies the last live input event it covers and optionally a stable track ID. A new key press can follow in the same block. The graph clears affected voices and delay lines and smooths the output change over about 2 ms. The [worker endpoint](../../engine/src/plugins/host/shared.rs) rejects old replies across processor resets. Internal silence preserves external MIDI note ownership and the scope of `midi.panic`.

## Verification and limits

[Callback tests](../../engine/src/audio/performance/tests.rs) compare the samples before and after a pause, including early resume, replacement of an idle stream, the next loop and the cut ramp. [Graph tests](../../engine/src/audio/graph/transport/tests.rs) check frozen control values, repeat pauses and independent track delays. [Hosted note tests](../../engine/src/audio/graph/hosted/mpe_tests.rs) check note identity and release timing with an in-memory instrument.

At `0a72cebb` Windows and macOS each passed 71 targeted tests, including 59 engine tests, 11 headless GUI tests and one CLI test. At 48 kHz, pausing one second into a three-second note produced its original note-off at frame 144000. The dry signal ended at frame 240000. The delay continued to decay. Samples matched continuous playback both when resuming early and when holding the pause through the tail. A separate Python SDK test checked global and single-track requests without a revision.

A shared effect has already mixed its inputs. A single-track cut preserves the other tracks, so some shared tails can remain. A shared instrument can also retain sound internally when a part's return reopens on a later attack. A global cut resets the whole group. Paused processing uses the remaining note duration, latency and a bounded tail budget. Hosted plans allow at least two seconds for release and cap declared tails at thirty seconds. No physical MIDI or audio device or third-party plug-in was used in these tests.
