# Priming hid the first overload on a low-latency strip

English | [中文](5fa38bf3-b053-4cb4-928a-1d2d4edbe623-level-meter-priming.zh.md)

## Trigger and cause

Suppose one track overloads only on its first frame and a parallel track adds 128 frames of latency. The first track can show zero clips even though its contribution reaches Master. This is a metering defect. The original requirement included post-fader overloads from the start of playback.

[Playback](../../engine/src/audio.rs) primes routing delays before the first output frame. Some plans prime on the control thread before the meter is attached. Others prime in the callback, which can finish priming partway through a block. Ignoring every strip until the master became audible discarded the early strip's first post-fader frames. The mix itself retained them in its routing delays.

## Fix and verification

[Graph compilation](../../engine/src/audio/graph.rs) now prepares preview-only meter delays before either form of priming. [Capture](../../engine/src/audio/graph/levels.rs) advances each delay by the rendered frame count, including when a source becomes inactive. The delay equals the remaining path to the master. Counting starts at the first output frame. The discarded master prefix never enters the records.

Static inspection confirmed both priming paths reach the aligned tap and offline graphs allocate no meter delays. The [regression](../../engine/src/audio/graph/levels/tests.rs) `levels_first_overload_survives_control_and_callback_priming` splits the 128-frame prefix into 97 and 31 frames and checks that the first overload counts once. It compiled and appeared in the Windows x64 test list at `83d26417`. It was not run. Audio execution, device timing and memory use on large delayed graphs remain unverified.

See also [losing the last meter report at plan replacement](fd5e7c2a-a1d3-4506-9ab4-f5982e1af823-level-meter-retirement.md).
