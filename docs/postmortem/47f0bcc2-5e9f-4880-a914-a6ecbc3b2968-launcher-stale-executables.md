# New controls are missing after a successful build

English | [中文](47f0bcc2-5e9f-4880-a914-a6ecbc3b2968-launcher-stale-executables.zh.md)

## Symptoms and reproduction

The cursor settings were present in an isolated GUI but absent after normal startup. First compare the paths and `--build-info` of the running engine, GUI and CLI with the worktree. A Git hash alone misses uncommitted resource edits.

## Cause and fix

The launcher assumed that any executables in `target/debug` were up to date. Normal startup runs a locked incremental build, takes the paths Cargo reports and verifies the complete build identity before publishing to `target/use`. The `-UseExisting` option verifies and reuses the deployed copy without invoking Cargo. On failure leave the previous set intact and report the error.

## Checks and limits

The launcher fixtures kept stale executables in place and accepted only the requested build. They also exercised fresh reuse and mixed identities. Check the actual GUI for both cursor editor strings. Finding both strings confirms that the build includes them. It does not show whether they appear on screen.

Source · [Velto-Build.ps1](../../tools/Velto-Build.ps1) · `ea9131a` · `47cb7f2` · `19c87a3`

Related cases · [Closing the GUI leaves the port occupied](c8852ae3-6894-48b0-8765-0fcdf217169c-occupied-engine-port.md) · [A VST3 device is listed but the host is unavailable](a5f54cb7-36f8-4a4d-b33c-aeb1b3311b4a-missing-vst3-bridge.md) · [Isolated Cargo builds still wait on the same directory](5fafcd02-99bc-4299-b93c-7613e8afbe69-cargo-shared-intermediate-lock.md) · [Windows denies the move of a verified staging directory](4b64e7c6-f7f2-4a43-a92c-3b36f9020108-staged-deployment-lock.md)
