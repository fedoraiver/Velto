# Desktop snapshots overstated permission to record

English | [中文](5edb8127-c127-4145-ae89-df28cf225d9f-desktop-audio-permissions.zh.md)

## Symptom and cause

A managed desktop with track-scoped `devices` or without `files` or `edit` could see both audio permissions enabled while the engine rejected the action. [Socket dispatch](../../engine/src/session.rs) set both outgoing flags from a single capability check and ignored the scope.

## Correction

Pass the verified connection ID explicitly after dispatch clears its temporary identity. Apply the [local grant checks](../../engine/src/session/participants/local.rs) separately to `input_allowed` and `recording_allowed` in both status and transport snapshots. A direct verified desktop keeps its existing access. The outgoing values never change session grants. [Revoking active input and takes](29ed4e50-96e8-4389-b850-81d45a68c189-managed-input-revocation.md) is a separate enforcement step.

## Verification and limits

[`desktop_snapshots_distinguish_global_input_and_recording_access`](../../engine/src/session/managed.rs) passed on macOS arm64. It compared `sync`, `get_context` and `audio_recording` status with synthetic desktop replies and temporary grants. [Direct desktop and private input checks](../../engine/src/session/devices/tests.rs) also passed. The visible controls and an actual desktop connection remain untested.
