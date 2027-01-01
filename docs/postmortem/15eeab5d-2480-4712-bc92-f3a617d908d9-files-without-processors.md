# Plug-in search finds the file but the picker has no processor

English | [中文](15eeab5d-2480-4712-bc92-f3a617d908d9-files-without-processors.zh.md)

## Symptoms and reproduction

Compare `list_plugins.modules[].classes` with the static file list. In one reported inventory, 305 modules exposed only 55 processors. Of the other 250 rows, 248 were candidates for a native scan. Two were linked data folders.

## Cause and fix

Finding a module path cannot supply processor classes for every format. Re-adding a search root does not fill that gap. When the user clicks **Scan visible pending modules**, the desktop queues eligible rows and pins their IDs, formats, paths and fingerprints. It advances only on matching scan and catalog replies. In `42ef37d`, cancelling a batch stopped subsequent requests and let the current scan finish. Under the [later cancellation rules](4a4aa743-7c35-410b-953a-637a0525d361-native-scan-deadlines.md), the desktop can also request cancellation of the current scan once it receives the ID from its own scan request. A busy engine or stale reply cannot establish ownership. Cancellation comes too late if the worker has already begun committing the result.

## Checks and limits

The six original `plugins::scan::tests` passed with simulated replies, including batch cancellation, missing permission, repeated tickets, errors and changed identities. Inventory counts are observations from one installation. There was no live scan or compatibility test.

Source · [scan.rs](../../ui/src/plugins/scan.rs) · `42ef37d`

Related cases · [A data directory appears as a failed plug-in](17b50f07-e0f0-4ef5-b4d3-89b597c457d7-linked-data-directory.md)
