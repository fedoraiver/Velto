# 001 · New controls are missing after a successful build

English | [中文](001-launcher-stale-executables.zh.md)

## Symptoms and reproduction

The cursor settings were present in an isolated GUI but absent after normal startup. First compare the paths and `--build-info` of the running engine, GUI and CLI with the worktree. A Git hash alone misses uncommitted resource edits.

## Cause and fix

The launcher treated the existence of `target/debug` executables as proof of freshness. Normal startup runs a locked incremental build, takes the paths Cargo reports and verifies the complete build identity before publishing to `target/use`. The `-UseExisting` option verifies and reuses the deployed copy without invoking Cargo. On failure leave the previous set intact and report the error.

## Checks and limits

The launcher fixtures kept stale executables in place and accepted only the requested build. They also exercised fresh reuse and mixed identities. Check the actual GUI for both cursor editor strings. Strings establish inclusion, not visible rendering.

Source · [Velto-Build.ps1](../../tools/Velto-Build.ps1) · `ea9131a` · `47cb7f2` · `19c87a3`

Related cases · [002](002-occupied-engine-port.md) · [003](003-missing-vst3-bridge.md) · [036](036-cargo-shared-intermediate-lock.md) · [040](040-staged-deployment-lock.md)
