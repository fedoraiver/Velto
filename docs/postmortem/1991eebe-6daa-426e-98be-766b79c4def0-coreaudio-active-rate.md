# A supported rate can differ from the opened rate

English | [中文](1991eebe-6daa-426e-98be-766b79c4def0-coreaudio-active-rate.zh.md)

A supported range could pass the final check when the actual rate was missing. Requery the endpoint on the control thread after initialization. Require the expected identity, a known matching rate and the complete format and channel layout before starting callbacks.

[`coreaudio.rs`](../../engine/src/audio/devices/coreaudio.rs)

`coreaudio_rate_switch_rechecks_identity_and_layout_before_start` passed, including loss of the rate after opening. The test opened no hardware stream.
