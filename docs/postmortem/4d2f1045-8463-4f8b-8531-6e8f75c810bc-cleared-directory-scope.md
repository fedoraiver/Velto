# Disabled plug-in folders reappear after switching launch lists

English | [中文](4d2f1045-8463-4f8b-8531-6e8f75c810bc-cleared-directory-scope.zh.md)

## Symptom and cause

Saving launch list B overwrote the only remembered selection for list A. Hashing raw path strings also treated a Windows case change as a fresh configuration.

## Correction

[Folder preferences](../../engine/src/plugins/folders.rs) retain a selection per ordered list of distinct normalized path and format pairs. Keep an empty selection distinct from missing preferences. A reset removes only the current entry.

## Regression and limits

`plugin_folders_keep_cleared_launch_scopes_separate_after_reopen` clears A, saves and resets B, then reopens settings with case variants and duplicate paths. It checks stored choices without opening a module.
