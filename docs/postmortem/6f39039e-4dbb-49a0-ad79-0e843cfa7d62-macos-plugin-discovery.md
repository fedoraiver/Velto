# The verified Mac desktop could not discover plug-ins

English | [中文](6f39039e-4dbb-49a0-ad79-0e843cfa7d62-macos-plugin-discovery.zh.md)

## Symptom and cause

On Apple silicon, the engine supported discovery but the verified desktop received `can_discover: false` in `list_plugins` even when it had permission. The [session](../../engine/src/session.rs) still checked for Windows x64. The [folder panel](../../ui/src/plugins/folders.rs) treated that response as a denial and suppressed discovery.

## Correction

Use the [engine's platform check](../../engine/src/plugins/mod.rs) together with the participant's current permissions. Only the verified desktop receives the discovery controls. Recheck authorization and the folder version when executing the request. See also [Discover uses a different folder list from the one displayed](4414a9d2-4f4b-451f-813b-470ad1970a0a-stale-discovery-folders.md).

**Scope change.** [Audio Units](../audio-units.md) are available only on macOS arm64. The default scope includes system registrations even when every folder is disabled. Explicit launch folders exclude registrations. Windows preserves existing Audio Units offline.

## Verification and limits

Four targeted checks passed on macOS arm64 using a temporary project and simulated replies.

- [Session](../../engine/src/session/plugin_editor/bindings.rs) — `audio_unit_default_scope_requires_the_verified_desktop_without_scanning` checks the client and connection identity.
- [Folders](../../ui/src/plugins/folders.rs) — `audio_unit_registry_is_independent_of_folders_and_never_starts_a_scan` checks the request when all folders are disabled.
- [Scan](../../ui/src/plugins/scan/tests.rs) — `audio_unit_scan_button_requires_desktop_access_and_pins_the_registration` checks permission and fingerprint.
- [Launch](../../ui/src/plugin_launch/tests.rs) — `audio_unit_cold_launch_never_runs_registration_metadata_or_opens_a_native_editor` checks that metadata alone cannot start a worker.

These checks did not query the system registry, run installed plug-ins, open audio devices or exercise Windows.
