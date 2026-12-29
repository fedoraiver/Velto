# Purging unused media invalidates package inventory

English | [中文](e24c1dc1-874b-4d96-ac7d-95223761fab1-package-purge-inventory.zh.md)

## Symptom and cause

Removing the last reference leaves an unlisted copied file or a link description with an extra entry. A pool-only edit can also leave the package reporting a clean state.

## Correction

The [purge preview](../../engine/src/session/resources/purge.rs) lists candidates. Confirmation recomputes the plan and refuses media or retained pool candidates before writing or clearing history. Track actual protection and safe cleanup changes as dirty. Never delete a linked original.

## Regression and limits

`package_purge_preserves_media_and_link_inventory_before_any_write` covers copy and link manifests. `package_protection_and_source_only_purge_mark_only_real_changes_dirty` checks dirty reporting. Only synthetic files are involved.
