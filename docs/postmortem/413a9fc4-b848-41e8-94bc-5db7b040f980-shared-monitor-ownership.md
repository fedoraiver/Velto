# Changing a shared monitor unexpectedly reports busy

English | [中文](413a9fc4-b848-41e8-94bc-5db7b040f980-shared-monitor-ownership.zh.md)

## Symptom and cause

The desktop has recording controls even in a session that shares only monitoring. Checking its effective permission made the engine treat shared monitoring as an exclusive recording session.

## Correction

[Device commands](../../engine/src/session/devices.rs) derive `monitoring_shared` from session grants. Changing monitoring on the same track preserves existing ownership, including an empty owner when a CLI or script armed shared monitoring. It grants no recording rights.

## Regression and limits

`input_only_monitoring_is_shared_in_both_directions_without_transferring_ownership` covers both opening orders. Also check `recording_grant_keeps_monitoring_exclusive_to_the_arming_connection`. These use a simulated device provider.
