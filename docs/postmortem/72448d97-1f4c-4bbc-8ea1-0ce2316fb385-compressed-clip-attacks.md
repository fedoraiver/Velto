# Compression can skip an isolated attack

English | [中文](72448d97-1f4c-4bbc-8ea1-0ce2316fb385-compressed-clip-attacks.zh.md)

## Reproduction and cause

Consider a one-second cut at 8 kHz with the same output rate, `stretch_ratio 0.25`, zero pitch shift and no Warp points. Put a single impulse at zero-based frame 320 inside the cut. In forward playback, that impulse should occur 10 ms into the output. A [source onset marker](../media-transients.md) can identify it even if synthesis misses it.

In the original overlap, a 160-frame output hop advanced 640 native frames. The two grains visited `[0, 160)` and `[480, 640)`. The [alignment search](../../engine/src/audio/media/stretch/alignment.rs) compared only short strips. Neither strip contained frame 320, and the next hop began at 640. At smaller compression factors the grain tails can meet with almost zero weight.

## Correction

When a hop advances farther than its pitch integral, [scan the native centers](../../engine/src/audio/media/process.rs) between its aligned boundaries in playback order. Use both rounded absolute cut edges and the appropriate fractional phase. [Pin isolated peaks](../../engine/src/audio/media/stretch.rs) to output centers and crossfade between successive pins at the requested pitch. Pins stay local to the hop. A seek reconstructs the same alignment without replaying earlier peak scans.

Use the stronger channel magnitude to keep opposite-polarity attacks. Check for cancellation during the scan. Preallocate the search buffers and limit pins to one per output frame, at most 4,096 per hop. The local crest test can miss closely spaced or quiet attacks in dense material.

## Verification and limits

A coordinate-only check covered 888 fractional interval partitions and 48,000 index mappings at 2×, 4× and 16× compression. With 4× compression, source index 320 maps to output index 80 forward and 1,919 in reverse. The [regressions](../../engine/src/audio/media/stretch/tests.rs) cover isolated attacks, Warp segments, a paged source, a 72,000-frame preview, seek, loop wrap and partial exports on both sides of the 65,536-frame streaming threshold. The review did not run these signal and rendering tests. Sound quality, real-time throughput and device behavior remain unverified.

Related decisions and edge cases · [Native processing scope](34823e9f-d5ea-4637-b4f3-76e0aff74366-unsupported-clip-processing.md) · [Rounding at a clip edge](672e04c2-db21-402a-98ed-a1074002f642-waveform-cut-roundoff.md)
