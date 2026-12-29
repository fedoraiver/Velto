# 057 · A second session can edit the unpacked project

English | [中文](057-package-second-writer.zh.md)

## Symptom and cause

Locking the outer file alone leaves its `files/project.velto` available through ordinary startup and project switching. Cleanup could then remove another writer’s working file.

## Correction

[Workspace](../../engine/src/package_workspace.rs) holds the inner project lock through cleanup. Reject direct opens and creation inside `.veltopack.workspace`, including canonical aliases. Keep that boundary for recovery directories too.

## Regression and limits

`explicit_open_is_exclusive_and_force_applies_only_once` checks both locks in a temporary directory. The managed session fixture tries to create `side.velto` inside the package. Hardware removal during cleanup remains untested.
