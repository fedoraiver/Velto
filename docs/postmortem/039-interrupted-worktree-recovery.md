# 039 · A failed task notification hides completed or recoverable work

English | [中文](039-interrupted-worktree-recovery.zh.md)

## Symptoms and reproduction

A keyboard verification task ended as failed even though the test had landed. A later Inspector task stopped with three modified files and no commit. Treat the two situations differently.

## Cause and fix

Read the run, then compare its working tree, branch history and the integrated tree. Look for equivalent cherry-picks as well as matching hashes. Reuse uncommitted changes in their original worktree. Reconstruct interrupted verification from the current source and named tests.

## Checks and limits

The keyboard test and extension packages were already integrated. The Inspector changes were resumed, committed and covered by the title and catalog tests. Neither a clean tree nor a completion notification proves that the intended checks ran.

Source · [keymap_tests.py](../../tools/keymap_tests.py) · `3d9151a` · `9be493b` · `860dad6` · `c0bc86f`

Related cases · [036](036-cargo-shared-intermediate-lock.md)
