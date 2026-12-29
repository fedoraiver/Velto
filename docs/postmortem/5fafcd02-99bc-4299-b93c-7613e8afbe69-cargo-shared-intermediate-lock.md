# Isolated Cargo builds still wait on the same directory

English | [中文](5fafcd02-99bc-4299-b93c-7613e8afbe69-cargo-shared-intermediate-lock.zh.md)

## Symptoms and reproduction

A worktree used a private target but still waited on a build lock. Check the effective intermediate directory as well as the final executable directory before suspecting a deadlock.

## Cause and fix

A machine-level build directory redirected intermediates independently of `CARGO_TARGET_DIR`. Use distinct `CARGO_BUILD_BUILD_DIR` values for independent worktrees. Serialize heavy builds and share one integrated test build where possible. Separate directories alone cannot remove CPU contention.

## Checks and limits

The launcher tests checked default paths, overrides and restoration of environment variables. During integration the queued check proceeded once the build lock cleared. Compare progress in object files and CPU time before interrupting a build. Timings depend on machine load.

Source · [Velto-Build.ps1](../../tools/Velto-Build.ps1) · `19c87a3`

Related cases · [New controls are missing after a successful build](47f0bcc2-5e9f-4880-a914-a6ecbc3b2968-launcher-stale-executables.md) · [Tests compile but the benchmark example cannot dispatch](fe0e2c57-f753-46d7-bba9-5a73101db36a-benchmark-dispatch-visibility.md) · [A failed task notification hides completed or recoverable work](d6330aa2-c3bc-4a4d-8c62-0f972ff57f2c-interrupted-worktree-recovery.md)
