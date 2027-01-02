# A saved device cannot open after engine restart

English | [中文](2bbec8a1-febd-446f-932c-be801161fbbb-cold-plugin-catalog.zh.md)

## Symptoms and reproduction

After a full restart the project still has a pinned device. The first double-click can fail with `Discover the pinned plugin processor first` even if the file has not moved.

## Cause and fix

`list_plugins` reads an in-memory catalog. The desktop now [restores the catalog on connection](b78bd19c-754f-41e4-9499-6230382ba15a-scan-cache-role.md). Explicitly opening a stopped instance still provides a fallback. On Windows x64 both paths share a versioned [startup request](../plugin-discovery.md). Wait for restoration, then verify the format, class and fingerprint. If the saved list lacks the pinned device, ask the user to refresh it. The host repeats the check. Do not scan executable factories on project load.

## Checks and limits

`explicit_open_rebuilds_a_cold_catalog_once_and_checks_the_pinned_class` covers waiting, successful matching and rejection of a changed class or fingerprint. Missing static or cached class data still requires an explicit scan. No real module was loaded.

Source · [plugin_launch.rs](../../ui/src/plugin_launch.rs) · `9903ead`

Related cases · [Repeated plug-in prompts after a desktop trust policy change](4339c307-08ea-4a58-b750-e8dd5bd27450-desktop-plugin-confirmations.md) · [Double-clicking a device label fails to open its editor](9773a49b-f7ac-48ab-a5a4-5c498ab2f0b3-editor-label-double-click.md)

## A refresh or another start wins the race

Open a saved instance and let the catalog return the exact pin. Before the desktop sends `control_plugin_host`, begin a catalog refresh or finish starting that instance elsewhere. In the first case [host lookup](../../engine/src/plugins/host/mod.rs) cannot use the catalog during the refresh. In the second case the instance already has a worker. The [session](../../engine/src/session/plugin_host.rs) used to report both as `denied`. A freshly placed device also skipped the catalog on every **Retry**, so an empty catalog could cause the same rejection indefinitely.

The session now reports these conflicts as `busy` before seeking approval or reserving a worker. The [launch queue](../../ui/src/plugin_launch.rs) checks the host again and verifies any running instance before opening its editor. A placement that still needs a worker waits for the refreshed catalog and checks its pin within the original deadline. An explicit [retry](../../ui/src/plugin_launch/loading.rs) can restore an empty catalog like a manual open. A catalog refusal stops the attempt. If the exact module has an error, show that reason unless a usable copy matches the same pin. A denied start, changed pin or [failed generation](e9b11688-dee3-480d-b751-c4c21a8f241e-worker-failure-cause.md) never authorizes an automatic restart.

Static inspection compared the lookup guards and reply branches before and after the change. Targeted Rust formatting, syntax, GUI path and whitespace checks passed. The session check `launch_contention_is_busy_before_requesting_approval` and the [desktop reply fixtures](../../ui/src/plugin_launch/tests/recovery.rs) cover contention, denial, retry and pin changes. They passed on macOS with synthetic replies. No real project, discovery job, worker or plug-in was opened. The cause of any particular installation's failure remains unverified.
