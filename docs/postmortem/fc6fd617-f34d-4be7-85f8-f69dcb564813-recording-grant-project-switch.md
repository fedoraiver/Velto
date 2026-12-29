# Recording permission disappears after changing projects

English | [中文](fc6fd617-f34d-4be7-85f8-f69dcb564813-recording-grant-project-switch.zh.md)

## Symptom and cause

After switching projects, a session started with the engine’s `--allow-audio-recording` flag kept monitoring but lost recording. Rebuilding the device status copied only the input grant.

## Correction

[Project replacement](../../engine/src/files.rs) now carries both session grants. Preserve the grants without copying an armed track, capture stream or pending take. An engine-launched desktop receives its extra access per request.

## Regression and limits

`explicit_device_grants_survive_a_project_switch_without_arming` first verifies input-only access, then enables recording, switches projects and checks that both grants remain. The fake backend opened no devices. Drivers remain untested.
