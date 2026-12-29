# A second session can edit the unpacked project

English | [中文](a10325c9-1369-46f9-bd30-d98189b5c47e-package-second-writer.zh.md)

## Symptom and cause

Locking the outer file alone leaves its `files/project.velto` available through ordinary startup and project switching. Cleanup could then remove another writer’s working file.

## Correction

[Workspace](../../engine/src/package_workspace.rs) holds the inner project lock through cleanup. Reject direct opens and creation inside `.veltopack.workspace`, including canonical aliases. Keep that boundary for recovery directories too.

## Regression and limits

`explicit_open_is_exclusive_and_force_applies_only_once` verifies workspace exclusivity and the inner lock. Startup separately acquires the outer project lock. The managed session test attempts to create `side.velto` inside the workspace. Hardware removal remains untested.
