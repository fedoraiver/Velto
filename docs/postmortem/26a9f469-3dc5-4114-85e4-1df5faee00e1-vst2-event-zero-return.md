# The first VST2 note retires an otherwise healthy worker

English | [中文](26a9f469-3dc5-4114-85e4-1df5faee00e1-vst2-event-zero-return.zh.md)

## Symptom and cause

A MIDI dispatcher can consume events and return zero. Requiring a positive result turned a successful delivery into a failure of the entire worker group.

## Correction

The worker validates event count, offsets, channels, keys and velocities. The [VST2 event packer](../../engine/src/plugins/host/vst2/midi.rs) checks note IDs, sends once and ignores the nonportable acknowledgement. Never retry on a zero return.

## Regression and limits

`vst2_zero_return_after_event_delivery_keeps_the_group_alive` uses a fake dispatcher. Check channel 16, the relative offset, a single release after reset and rejection of an invalid ID. This covers event data only.
