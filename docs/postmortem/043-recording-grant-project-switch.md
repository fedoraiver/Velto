# 043 · Recording permission disappears after changing projects

English | [中文](043-recording-grant-project-switch.zh.md)

## Symptom and cause

Opening a new project left monitoring available, but a client launched with `--allow-audio-recording` lost recording access. The project swap rebuilt the device status and copied only the input grant.

## Correction

[Project replacement](../../engine/src/files.rs) now carries both session grants. Preserve the grants without copying an armed track, capture stream or pending take. An engine-launched desktop receives its extra access per request.

## Regression and limits

`explicit_device_grants_survive_a_project_switch_without_arming` checks both flags before and after `new_project`, with zero device opens. It passed with a fake backend. Driver behavior remains untested.
