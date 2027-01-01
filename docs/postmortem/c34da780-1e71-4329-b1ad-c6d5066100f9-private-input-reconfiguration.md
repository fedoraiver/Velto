# A remote configuration change can drop a private take

English | [中文](c34da780-1e71-4329-b1ad-c6d5066100f9-private-input-reconfiguration.zh.md)

## Symptom and cause

Reconfiguration closes streams. A client without input access could indirectly disarm the desktop or ask to disarm it directly. The old emergency stop assumed every arm was shared.

## Correction

[Input access checks](../../engine/src/session/devices.rs) apply to both operations while a private input is active. Preserve safe internal shutdown on disconnect or failure. A request that leaves settings unchanged must not interrupt a take.

## Regression and limits

`private_desktop_input_rejects_remote_disarm_and_reconfiguration` checks remote attempts against a simulated arm. This test does not capture sound or verify a physical device.
