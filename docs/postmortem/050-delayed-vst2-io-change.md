# 050 · A delayed I/O notification retires an unchanged VST2 instance

English | [中文](050-delayed-vst2-io-change.zh.md)

## Symptom and cause

A plug-in can publish a latency notification during initialization and deliver it later. A sticky flag set on every notification then invalidates the already validated layout.

## Correction

[The host callback](../../engine/src/plugins/host/vst2/callback.rs) compares the actual configuration with the approved one. Accept repeated announcements while those values match. After a real change, do not silently reactivate the old configuration.

## Regression and limits

`vst2_repeated_io_notifications_only_retire_changed_configurations` checks simulated repeated and changed notifications. It does not exercise a vendor message pump.
