# 053 · Curve playback contaminates a parameter snapshot

English | [中文](053-vst2-parameter-baseline.zh.md)

## Symptom and cause

A V2P1 checkpoint reads the current program and parameters. The last host automation value can mask the underlying user setting. Blindly restoring an earlier value can erase an intervening manual edit.

## Correction

[automation.rs](../../engine/src/plugins/host/vst2/automation.rs) retains the original baseline across consecutive verifiable writes and updates the latest exact readback in preallocated slots. Substitute only while the readback still matches. External changes invalidate the record. Program changes and restoration clear it.

## Regression and limits

The three `vst2::automation::tests` metadata checks passed. Imprecise readback can still prevent an undo. The tests do not establish native plug-in compatibility.
