# Platform worktrees started from different revisions

English | [中文](4b618c16-5be9-48b6-87c5-af57f694a534-platform-worktree-base.zh.md)

## Symptom and cause

The first five macOS assignments used the last Apple Silicon port commit, `4d275f57`. Windows had already integrated equivalent copies of its two fixes and advanced to `b18e3b20`. The selected base missed 13 Windows changes. The trees differed in 79 files, including the audio device and ARA code. Checking for the two fixes alone missed that difference.

## Recovery and prevention

Pause new assignments and preserve work on each branch. The five worktrees were clean with no local commits above their original base. After the Windows checks, we verified a Git bundle against its digest and prerequisite, fast-forwarded the macOS project and retained a backup ref for each existing branch. We moved those five branches to the verified commit and started the two remaining assignments there. If a worktree contains edits, coordinate with its owner before moving it.

The [dispatch workflow](../../.agents/skills/velto-task-dispatch/SKILL.md) now records the complete commit and tree IDs before dispatch. Check both on each machine and in each worktree. Keep subsequent integration changes separate until both platforms can verify the same candidate.

## Verification and limits

Compare `git rev-parse HEAD` and `git rev-parse HEAD^{tree}` on each checkout. Both local mainlines and seven macOS worktrees reported commit `b18e3b20d9084111ae89d988eccbd90cf1047e7c` and tree `91ec9d85627170e6fd07c89f2b00777a18bba965` before work resumed. The [task pool check](../../.agents/skills/velto-task-dispatch/scripts/check_pool.py) found no missing assignments or unresolved dependencies in MAC01 through MAC11. The matching source trees establish a common starting point. Each platform still needs its own build and regression evidence for the integrated changes.
