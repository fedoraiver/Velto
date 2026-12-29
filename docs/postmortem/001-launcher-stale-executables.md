# 001 · New controls are missing after a successful build

English | [中文](001-launcher-stale-executables.zh.md)

## Symptoms and reproduction

The cursor settings were present in an isolated GUI but absent after normal startup. First compare the paths and `--build-info` of the running engine, GUI and CLI with the worktree. A Git hash alone misses uncommitted resource edits.

## Cause and fix

The launcher treated the existence of `target/debug` executables as proof of freshness. Invoke locked incremental Cargo, take its reported paths and verify the complete build identity before publishing the set to `target/use`. On failure leave the previous set intact and report the error.

## Checks and limits

The launcher fixtures kept stale executables in place and accepted only the requested build. They also exercised fresh reuse and mixed identities. Check the actual GUI for both cursor editor strings. Strings establish inclusion, not visible rendering.

Source · [Velto-Build.ps1](../../tools/Velto-Build.ps1) · `ea9131a` · `47cb7f2` · `19c87a3`

Related cases · [002](002-occupied-engine-port.md) · [003](003-missing-vst3-bridge.md)
