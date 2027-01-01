# Simultaneous plain notes could cut off a new MPE member

English | [中文](79939f26-7312-461a-99b0-d8ecaa35202e-mpe-member-reservation.zh.md)

## Trigger and cause

At one offset, send an expressive note in a lower slot and a plain note on channel 2 in a higher slot. In `59b6a707` the MIDI 1.0 converter assigned channel 2 to the first attack. The second immediately released it and reset its controls, even with channels 3 through 16 free. Swapping the slots changed the result. A fixed instrument part or a live attack could produce the same conflict.

## Fix

[VST2](../../engine/src/plugins/host/vst2/midi.rs) and [CLAP MIDI](../../engine/src/plugins/host/clap/process.rs) now pass whole frames to the [member allocator](../../engine/src/plugins/host/shared/mpe.rs). It processes releases, plain and fixed attacks, expressive attacks, then updates. A later frame can still reclaim a member. Before reuse, the allocator releases the old key and resets the axes it used. Late messages must match the slot, attack ID, source channel and key.

## Verification and limits

The [MIDI byte tests](../../engine/src/plugins/host/shared/mpe/tests.rs) cover both slot orders in `mpe_members_reserve_plain_live_and_fixed_channels_in_either_slot_order` and check the next frame in `mpe_members_reset_before_reuse_and_reserve_only_the_current_frame`. Both tests passed. The allocator kept channels 2, 3 and 4 for the reserved notes and assigned channel 5 to the expressive attack. Static inspection confirmed both converters pass the full frame. Receiver behavior and audible results remain unverified.

See also [keeping a frame together across packets](9e804524-7378-443d-b50f-3c91b35c9636-dense-note-packets.md).
