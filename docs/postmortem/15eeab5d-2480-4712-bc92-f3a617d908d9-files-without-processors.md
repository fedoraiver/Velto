# Plug-in search finds the file but the picker has no processor

English | [中文](15eeab5d-2480-4712-bc92-f3a617d908d9-files-without-processors.zh.md)

## Symptoms and reproduction

Compare `list_plugins.modules[].classes` with the static file list. In one reported inventory, 305 modules exposed only 55 processors. Of the other 250 rows, 248 were candidates for a native scan. Two were linked data folders.

## Cause and fix

Finding a module path cannot supply processor classes for every format. Re-adding a search root does not fill that gap. The new desktop workflow queues only eligible pending rows after an explicit click. Pin the visible IDs, formats, paths and fingerprints. Advance on matching scan and catalog replies. A busy engine or a stale reply cannot prove ownership of a scan. Cancel drains the current item.

## Checks and limits

Six `plugins::scan::tests` passed with simulated replies, including cancellation, missing permission, repeated tickets, errors and changed identities. Inventory counts are observations from one installation. There was no live scan or compatibility test.

Source · [scan.rs](../../ui/src/plugins/scan.rs) · `42ef37d`

Related cases · [A data directory appears as a failed plug-in](17b50f07-e0f0-4ef5-b4d3-89b597c457d7-linked-data-directory.md)
