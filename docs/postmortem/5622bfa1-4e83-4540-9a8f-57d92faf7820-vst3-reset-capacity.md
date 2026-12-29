# VST3 reset releases could exhaust the first packet’s event list

English | [中文](5622bfa1-4e83-4540-9a8f-57d92faf7820-vst3-reset-capacity.zh.md)

## Trigger and cause

When a new plan reuses a MIDI-enabled device, the first block has `continuous == 0`. In `2669c0f`, [the VST3 bridge](../../engine/src/plugins/host/native/bridge.cpp) began sending a Note Off for each active entry in `held[128]` before appending the new block’s notes. Both loops wrote to the same 256-entry `EventList`. Even one old note plus a full packet required 257 entries. A failed `addEvent` made the bridge return code `8` before processing the block.

## Reserve space for both loops

Commit `6d693f2` changed the local list to `EventList events{256 + 128}`. The bridge can now prepend all 128 releases at offset zero with their original channel, key and note ID, then append up to 256 incoming events. The [Rust packet limit](../../engine/src/plugins/host/shared.rs) and [native block layout](../../engine/src/plugins/host/native/bridge.h) still allow 256 notes. The extra capacity belongs only to the bridge.

## Static verification and limits

Comparing both loop bounds with the allocation gives a maximum of 384 entries. With no held notes the maximum remains 256. [`part_note_ids_preserve_channels_across_overlaps_releases_and_reuse`](../../engine/src/audio/graph/hosted.rs) checks release identity and ordering on the Rust side. It does not exercise the native list.

The earlier MSVC build succeeded. This review checked source only. The full reset case with 128 held notes and 256 incoming events remains unverified at runtime. No evidence establishes that MODO BASS encountered this boundary. See also [a lost short note](2f6a263b-b5d2-479b-ba3f-95d558e3533c-queued-live-tap.md) and [premature foreground output closure](47e980c7-58cb-446f-9425-ca4afacd4aa0-foreground-output-tail.md).
