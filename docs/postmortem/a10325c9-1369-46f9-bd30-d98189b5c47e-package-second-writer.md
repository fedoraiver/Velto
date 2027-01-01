# A second session can edit the unpacked project

English | [中文](a10325c9-1369-46f9-bd30-d98189b5c47e-package-second-writer.zh.md)

## Symptom and cause

When Velto locked only the outer file, a second session could open `files/project.velto` at startup or when switching projects. Cleanup could then remove another writer's working file.

## Correction

[Workspace](../../engine/src/package_workspace.rs) holds the inner project lock through cleanup. Reject direct opens and creation inside `.veltopack.workspace`, including canonical aliases. Keep that boundary for recovery directories too.

## Regression and limits

`explicit_open_is_exclusive_and_force_applies_only_once` verifies workspace exclusivity and the inner lock. Startup separately acquires the outer project lock. The [managed session test](../../tools/managed_session_tests.py) originally tried to create `side.velto` inside the workspace. Since `9bfb043b`, it checks that the Manager refuses to create `side.veltopack` there and leaves the original package unchanged. Hardware removal remains untested.
