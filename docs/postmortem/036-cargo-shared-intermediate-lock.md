# 036 · Isolated Cargo builds still wait on the same directory

English | [中文](036-cargo-shared-intermediate-lock.zh.md)

## Symptoms and reproduction

A worktree used a private target but still waited on a build lock. Check the effective intermediate directory as well as the final executable directory before suspecting a deadlock.

## Cause and fix

A machine-level build directory redirected intermediates independently of `CARGO_TARGET_DIR`. Use distinct `CARGO_BUILD_BUILD_DIR` values for independent worktrees. Serialize heavy builds and share one integrated test build where possible. Separate directories alone cannot remove CPU contention.

## Checks and limits

The launcher tests checked default paths, overrides and restoration of environment variables. During integration the queued check proceeded once the build lock cleared. Compare progress in object files and CPU time before interrupting a build. Timings depend on machine load.

Source · [Velto-Build.ps1](../../tools/Velto-Build.ps1) · `19c87a3`

Related cases · [001](001-launcher-stale-executables.md) · [037](037-benchmark-dispatch-visibility.md) · [039](039-interrupted-worktree-recovery.md)
