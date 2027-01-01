# A cancellation test assumed every attack reused slot zero

English | [中文](1fbe6876-a88e-4094-80e7-070561ad9c27-midi-queue-slot-test.zh.md)

## Trigger and cause

Queue two attacks across a processor reorder and a project change before consuming either. A test expected both starts in slot zero. [The allocator](../../engine/src/audio/live/input.rs) can reserve unconsumed starts after a normal lift and can reclaim cancelled slots. The invariant is that cancellation targets the correct attack.

## Fix and checks

[The regression](../../engine/src/audio/midi_chain/live_tests.rs) `midi_chain_reorder_and_project_switch_invalidate_only_the_old_attacks` now reads the slot of each start and checks the corresponding stop mask and cancellation flag. The isolated cancellation regression passed. Static inspection confirms that the allocator and the distinction between lift and cancellation are unchanged. No callback or hosted instrument was exercised. See [the original queued tap failure](2f6a263b-b5d2-479b-ba3f-95d558e3533c-queued-live-tap.md) and [pedal state during initialization](aabf3d16-a318-469c-82ed-904a2a447a0e-midi-first-pedal.md).
