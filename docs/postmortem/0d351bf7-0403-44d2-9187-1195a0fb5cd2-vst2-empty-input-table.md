# A zero-input VST2 instrument receives a null pointer table

English | [中文](0d351bf7-0403-44d2-9187-1195a0fb5cd2-vst2-empty-input-table.zh.md)

## Symptom and cause

A zero-channel instrument can still construct a zero-length slice from the supplied pointer. Passing null violates the slice constructor’s alignment and non-null requirements.

## Correction

[The VST2 processor](../../engine/src/plugins/host/vst2/process.rs) builds a two-pointer table on the stack for each call. Pass its address for both zero-input instruments and stereo effects. Preserve the declared input count and keep the table alive through the call.

## Regression and limits

Verify the common call site uses no extra heap allocation and compile the Windows target. This is a source and build check only. No processor was run.
