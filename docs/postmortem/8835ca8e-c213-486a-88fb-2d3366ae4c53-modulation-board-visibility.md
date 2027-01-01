# Modulator layout exposed a private Mixer type

English | [中文](8835ca8e-c213-486a-88fb-2d3366ae4c53-modulation-board-visibility.zh.md)

## Trigger and cause

Compiling the GUI with modulation enabled emitted Rust's `private_interfaces` warning. [Board::sync_modulation](../../ui/src/panels/mixer/board.rs) was visible throughout the crate while its `Metrics` argument was visible only in Mixer.

## Correction and verification

The only caller is [the Mixer panel](../../ui/src/panels/mixer.rs). Matching the method's visibility to `Metrics` keeps the layout details local and leaves position calculations unchanged. Check the GUI compilation log for the warning. This check does not evaluate layout on a native display.

The Windows GUI test build completed without warnings. All five headless modulation and VCA checks passed again after the visibility change.
