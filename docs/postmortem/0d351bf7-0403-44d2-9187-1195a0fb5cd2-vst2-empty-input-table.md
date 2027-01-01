# A zero-input VST2 instrument receives a null pointer table

English | [中文](0d351bf7-0403-44d2-9187-1195a0fb5cd2-vst2-empty-input-table.zh.md)

## Symptom and cause

A zero-channel instrument can still construct a zero-length slice from the supplied pointer. Passing null violates the slice constructor's alignment and non-null requirements.

## Correction

The original fix supplied a stack table even for zero inputs. With variable pin counts, [the VST2 processor](../../engine/src/plugins/host/vst2/process.rs) passes `as_mut_ptr()` from the input and output slices prepared by [`Pins::pointers`](../../engine/src/plugins/host/vst2/pins.rs). An empty input slice supplies an aligned, non-null address with zero entries. Keep the declared count at zero and never dereference that address. The processor owns the tables throughout the call and rebuilds their entries for each span without allocating.

## Regression and limits

The original source and build check ran no processor. Static review of the new call site confirmed that zero inputs follow the same path as other layouts. `vst2_split_pointer_indices_cover_only_declared_planes` checks the address, alignment, table lengths and offsets across spans. `vst2_zero_input_instrument_uses_only_selected_return_slots` covers sparse returns. The Windows x64 build and both tests passed at `b18e3b20`. Neither test called a vendor processor.

See also [VST2 layout declarations and recovery](2efaac68-6c22-4f17-b527-6b6a7f52faff-vst2-layout-identity.md).
