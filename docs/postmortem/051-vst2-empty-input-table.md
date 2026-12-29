# 051 · A zero-input VST2 instrument receives a null pointer table

English | [中文](051-vst2-empty-input-table.zh.md)

## Symptom and cause

A zero-channel instrument can still construct a zero-length slice from the supplied pointer. Passing null violates the slice constructor’s alignment and non-null requirements.

## Correction

[The VST2 processor](../../engine/src/plugins/host/vst2/process.rs) always passes the address of the prepared input pointer table. Keep the instrument's declared input count at zero. Do not allocate a new table in the callback.

## Regression and limits

Check both branches in `Processor` and compile the non-test Windows target. The table lives across the foreign call. This is a source and build check only. No processor was run.
