# 048 · Changing a shared monitor unexpectedly reports busy

English | [中文](048-shared-monitor-ownership.zh.md)

## Symptom and cause

The desktop has recording controls even in a session that shares only monitoring. Checking its effective permission made the engine treat shared monitoring as an exclusive recording session.

## Correction

[Device commands](../../engine/src/session/devices.rs) derive `monitoring_shared` from the session grants. A second connection may change monitoring on the same track without taking ownership. Keep recording ownership with the opening connection.

## Regression and limits

`input_only_monitoring_is_shared_in_both_directions_without_transferring_ownership` covers both opening orders. Also check `recording_grant_keeps_monitoring_exclusive_to_the_arming_connection`. These use a simulated device provider.
