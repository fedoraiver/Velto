# A failed task notification hides completed or recoverable work

English | [中文](d6330aa2-c3bc-4a4d-8c62-0f972ff57f2c-interrupted-worktree-recovery.zh.md)

## Symptoms and reproduction

A keyboard verification task reported failure even though the integrated branch already included the test. A later Inspector task stopped with three modified files and no commit. Treat the two situations differently.

## Cause and fix

Read the run, then compare its working tree, branch history and the integrated tree. Look for equivalent cherry-picks as well as matching hashes. Reuse uncommitted changes in their original worktree. Reconstruct interrupted verification from the current source and named tests.

## Checks and limits

The keyboard test and extension packages were already integrated. The Inspector changes were resumed, committed and covered by the title and catalog tests. Neither a clean tree nor a completion notification proves that the intended checks ran.

Source · [keymap_tests.py](../../tools/keymap_tests.py) · `3d9151a` · `9be493b` · `860dad6` · `c0bc86f`

Related cases · [Isolated Cargo builds still wait on the same directory](5fafcd02-99bc-4299-b93c-7613e8afbe69-cargo-shared-intermediate-lock.md)
