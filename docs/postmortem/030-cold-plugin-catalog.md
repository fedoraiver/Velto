# 030 · A saved device cannot open after engine restart

English | [中文](030-cold-plugin-catalog.zh.md)

## Symptoms and reproduction

After a full restart the project still has a pinned device. The first double-click can fail with `Discover the pinned plugin processor first` even if the file has not moved.

## Cause and fix

`list_plugins` reads an in-memory catalog. Only an explicit open of a stopped instance may trigger this recovery. When the catalog is cold, request static discovery once, wait for completion, and verify format, class and fingerprint. The host repeats the check. Do not scan executable factories on project load.

## Checks and limits

`explicit_open_rebuilds_a_cold_catalog_once_and_checks_the_pinned_class` covers waiting, successful matching and rejection of a changed class or fingerprint. Missing static or cached class data still requires an explicit scan. No real module was loaded.

Source · [plugin_launch.rs](../../ui/src/plugin_launch.rs) · `9903ead`

Related cases · [027](027-desktop-plugin-confirmations.md) · [031](031-editor-label-double-click.md)
