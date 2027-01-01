# The VCA fader failed to compile when consuming a drag

English | [中文](ef2d34de-3b99-4a50-be83-b5474db2cbfd-vca-drag-state.zh.md)

## Trigger and cause

Compiling the Mixer against egui 0.36.2 failed with E0277. The temporary-state helper `remove_temp` requires a default value, while a [VCA drag](../../ui/src/panels/mixer/vca/controls.rs) exists only after a press and carries a frame number and gain.

## Correction

Read the optional drag and remove its entry in one data access. Reinsert it only while the same control still owns a valid drag. The initial press, release, pointer loss and project revision decide whether an edit can be sent.

## Verification

[The headless fader regression](../../ui/src/panels/mixer/vca/tests.rs) checks preview, a single commit on release, pointer loss and a changed revision. It clears the unused texture delta after each simulated frame as described in [An egui input test aborts after its assertions](d5ed8b76-f915-46fb-bac9-c7a95e116eb4-headless-texture-delta.md). Native windows and platform pointer capture remain untested.

The Windows test build succeeded after the change. The headless fader check passed, including cancellation and release on another revision.
