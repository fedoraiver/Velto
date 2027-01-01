# A data directory appears as a failed plug-in

English | [中文](17b50f07-e0f0-4ef5-b4d3-89b597c457d7-linked-data-directory.zh.md)

## Symptoms and reproduction

On Windows, a VST search root can contain a junction such as `SurgeXTData`. Look for rows with no fingerprint, no processor classes and a link warning before diagnosing the instrument.

## Cause and fix

Discovery classified every rejected link as a failed module. Check the directory entry without following it. Skip linked support entries during recursion. Keep an error for an explicitly configured linked root or a candidate with the format's plug-in extension. Never traverse the target.

## Checks and limits

`linked_support_entries_do_not_create_failed_modules` and `linked_roots_and_plugin_candidates_remain_unscannable_errors` cover the classification. No installed folders or plug-ins were scanned.

Source · [discovery.rs](../../engine/src/plugins/discovery.rs) · `8ca83a7`
