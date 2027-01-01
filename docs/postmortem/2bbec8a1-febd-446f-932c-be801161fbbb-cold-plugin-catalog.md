# A saved device cannot open after engine restart

English | [中文](2bbec8a1-febd-446f-932c-be801161fbbb-cold-plugin-catalog.zh.md)

## Symptoms and reproduction

After a full restart the project still has a pinned device. The first double-click can fail with `Discover the pinned plugin processor first` even if the file has not moved.

## Cause and fix

`list_plugins` reads an in-memory catalog. The desktop now [restores the catalog on connection](b78bd19c-754f-41e4-9499-6230382ba15a-scan-cache-role.md). Explicitly opening a stopped instance still provides a fallback. When the catalog is empty, request static discovery once, wait for completion, and verify format, class and fingerprint. The host repeats the check. Do not scan executable factories on project load.

## Checks and limits

`explicit_open_rebuilds_a_cold_catalog_once_and_checks_the_pinned_class` covers waiting, successful matching and rejection of a changed class or fingerprint. Missing static or cached class data still requires an explicit scan. No real module was loaded.

Source · [plugin_launch.rs](../../ui/src/plugin_launch.rs) · `9903ead`

Related cases · [Repeated plug-in prompts after a desktop trust policy change](4339c307-08ea-4a58-b750-e8dd5bd27450-desktop-plugin-confirmations.md) · [Double-clicking a device label fails to open its editor](9773a49b-f7ac-48ab-a5a4-5c498ab2f0b3-editor-label-double-click.md)
