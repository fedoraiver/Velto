# 035 · A prepared clip still requires an unavailable processor

English | [中文](035-unsupported-clip-processing.zh.md)

## Symptoms and reproduction

A user decision narrowed native audio to basic operations. Projects can still contain pitch, stretch and Warp data. File preparation alone cannot establish whether a particular placement can be processed.

## Cause and fix

Keep anchors and source-time mapping intact. Query `clips.unsupported_processing` separately from `media.prepared`. Report unsupported placements during preview and refuse affected export requests. Do not infer processing capability from the presence of a generic insert.

## Checks and limits

Metadata checks distinguished an unloaded file from an unsupported edit. Review audible range and track selection before rejecting an entire batch. No decoding, DSP, listening or actual export was verified.

Source · [process.rs](../../engine/src/audio/media/process.rs) · `3e32861` · `8a43373`

Related cases · [025](025-instrument-fallback-after-crash.md)
