# A prepared clip still requires an unavailable processor

English | [中文](34823e9f-d5ea-4637-b4f3-76e0aff74366-unsupported-clip-processing.zh.md)

## Symptoms and reproduction

A user decision narrowed native audio to basic operations. Projects can still contain pitch, stretch and Warp data. File preparation alone cannot establish whether a particular placement can be processed.

## Cause and fix

Keep anchors and source-time mapping intact. Preview skips unsupported clips and retains only the first unsupported processing error. Query `clips.unsupported_processing` for every placement to obtain the full list. Check `media.prepared` separately and refuse affected export requests. Do not infer processing capability from the presence of a generic insert.

## Checks and limits

Metadata checks distinguished an unloaded file from an unsupported edit. Review audible range and track selection before rejecting an entire batch. No decoding, DSP, listening or actual export was verified.

Source · [media.rs](../../engine/src/audio/media.rs) · [tests.rs](../../engine/src/session/media/tests.rs) · `3e32861` · `8a43373`

Related cases · [A failed instrument reverts to the built-in sound](b1c39b3f-baeb-4ef0-a104-deec2488c0e9-instrument-fallback-after-crash.md)
