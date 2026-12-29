# 061 · Purging unused media invalidates package inventory

English | [中文](061-package-purge-inventory.zh.md)

## Symptom and cause

Removing the last reference leaves an unlisted copied file or a link description with an extra entry. A pool-only edit can also leave the package reporting a clean state.

## Correction

[Preview the purge](../../engine/src/session/resources/purge.rs) against the current inventory. Reject destructive candidates before changing text, history or files. Track actual protection and safe cleanup changes as dirty. Never delete a linked original.

## Regression and limits

`package_purge_preserves_media_and_link_inventory_before_any_write` covers copy and link manifests. `package_protection_and_source_only_purge_mark_only_real_changes_dirty` checks dirty reporting. Only synthetic files are involved.
