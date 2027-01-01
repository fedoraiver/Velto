# Freeze test jobs need an explicit offline mode

English | [中文](7682b01c-1684-47be-bf67-a8c7efc51f6c-offline-freeze-job-fixture.zh.md)

## Trigger and cause

Building the [hosted freeze tests](../../engine/src/exports/freeze_tests.rs) together with real-time export failed with Rust error `E0063` in `terminal_fixture`. The fixture creates an [export job](../../protocol/src/lib.rs) directly so that it can check publication without running a worker. It missed the new `realtime` and `realtime_input` fields.

## Correction

Set `realtime` to `false` and `realtime_input` to `None`, matching the [consolidation request](../../engine/src/exports/consolidate.rs). A freeze may request a plug-in host separately. That choice does not select a device or live input.

## Verification and limits

The locked offline test build for the engine, UI and protocol succeeded on macOS arm64. Both `hosted_freeze_terminal_metadata_round_trips_enabled_devices_and_reopens` and `hosted_freeze_terminal_metadata_rejects_revocation_and_rolls_back_conflicts` passed using temporary packages and opaque bytes. No device, plug-in, decoder or export worker ran.

## Combining freeze with batch loudness

Source inspection found one more field to set in the same fixture. Set `loudness` to `None` to match the [writer’s exclusion for freeze and consolidation](../../engine/src/audio/wav.rs). The combined offline test build and both terminal metadata tests above passed on macOS arm64. This check covered the job description only. The [realtime loudness path](c3c32edc-d293-4258-a590-ffb541316397-realtime-export-loudness.md) was not executed.
