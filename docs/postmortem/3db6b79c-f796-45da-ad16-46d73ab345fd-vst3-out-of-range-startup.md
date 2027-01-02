# An out-of-range VST3 startup value blocks a whole controller

English | [中文](3db6b79c-f796-45da-ad16-46d73ab345fd-vst3-out-of-range-startup.zh.md)

## Evidence and cause

At `a1cf89c4`, FM8 passed bus negotiation, then failed with `stage=create`, `reason=parameter_metadata` and zero flags. The [bridge](../../engine/src/plugins/host/native/bridge.cpp) reported 1,103 rows. At index 26, `getParamNormalized` returned `-0.010101010091602802` for ParamID 25. The declared default was zero. [Runtime validation](../../engine/src/plugins/host/native/status.rs) rejected the entire controller. Substituting the default or clamping the reading would give [automation](../../engine/src/plugins/host/schedule.rs) a fabricated value to write back when a curve ends.

## Correction

Keep every ID, native index, step count and capability in the worker. If a finite startup reading falls outside [0, 1], omit that row from published parameters and deny its [mapped reads and staged edits](../../engine/src/plugins/host/native.rs) for the lifetime of the instance. A later reading cannot establish the original startup value. Nonfinite readings, reserved or duplicate IDs and newly invalid readings on published parameters still fail validation.

On a title or value notification, validate every row by ID before replacing the index map. For controllers with omitted rows, repeat that check after restoring state even without a notification. [Checkpoint verification](../../engine/src/plugins/host/worker.rs) still requires exact state readback. The bridge still verifies the final value of a notified edit on a separate instance.

## Verification and limits

The recorded value fails the original range check. On a synthetic table matching the observed count and failing row, 1,102 rows have valid startup readings. The [regressions](../../engine/src/plugins/host/native/status_tests.rs) cover both sides of the range, nonfinite readings, reordering, later valid readings, capability drift, restore failure and refusal of mapped access. Targeted Rust formatting and whitespace checks passed. Compilation, regression execution, live FM8 admission and a save and restore cycle remain for integration.

Related case · [Large VST3 controllers fail before the first parameter read](685fef95-5991-4c2a-9460-a3e2d08f5a5c-large-vst3-controllers.md)
