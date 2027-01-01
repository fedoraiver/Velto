# Streamed playback at loop boundaries

English | [中文](d4c89112-a481-4755-a91b-3d2414783e79-media-loop-boundaries.zh.md)

## Two clocks at the loop boundary

Use a plan above the 256 MiB streaming threshold. Enable whole-project looping with no explicit loop bounds and seek during playback to the project end. A nearby beat can also round to that frame. [Playback preparation](../../engine/src/audio.rs) already considered the transport stopped, but still tried to create a streaming window at the excluded end. This produced `Invalid media window bounds.` and the [session](../../engine/src/audio/transport.rs) closed the device on the plan error.

During playback, routing latency can bring the input to the loop boundary before the output. If the first page after the wrap was missing, a valid prefix could have reached the output without advancing the reported playhead. The outer loop accounted for the whole output fragment only after the inner loop had handled both sides of the wrap.

## Change and verification

Use one playing condition for the scheduled clock, media preparation and initial transport state. End the output fragment at the earlier input or output boundary, so the playhead accounts for the available prefix before checking the wrapped input.

The [metadata regression](../../engine/src/audio/media/tests.rs) reproduced the invalid window before the fix. Both exact and rounded end positions now pass on Windows x64. The [page-tag test](../../engine/src/audio/media/stream.rs) checks a seven-frame prefix followed by a missing page with 128 frames of latency. These checks do not measure audible continuity or exercise a device.

Related case · [Bounded media plans](ba641170-64d3-41c7-9a96-c068b01e1fe2-bounded-media-plans.md)
