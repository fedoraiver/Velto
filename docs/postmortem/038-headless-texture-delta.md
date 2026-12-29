# 038 · An egui input test aborts after its assertions

English | [中文](038-headless-texture-delta.zh.md)

## Symptoms and reproduction

A headless frame may produce valid geometry and still fail on disposal. The same failure recurred in piano, mouse and timecode tests.

## Cause and fix

The test discarded a nonempty `TexturesDelta` that a rendering backend would normally consume. In a headless fixture inspect the output first and explicitly clear unused texture updates. Do not discard them in the real renderer.

## Checks and limits

The corrected simulated input and timecode cases passed. Check that the intended named cases actually ran and that subsequent frames complete. This only tests fixture ownership, not GPU uploads.

Source · [piano.rs](../../ui/src/keyboard/tests/piano.rs) · `07435dc` · `9cfbab0` · `8a9ed1c`

Related cases · [010](010-timecode-stretched-frame.md)

The same assertion interrupted all five collaboration panel tests. After disposing each frame's texture delta, the five tests passed in the 159-case headless run. See [the panel tests](../../ui/src/collaboration.rs).
