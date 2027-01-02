# Use Audio Units on macOS

English | [中文](audio-units.zh.md)

Velto hosts AUv2 and AUv3 on Apple silicon. Use the macOS system registration for an instrument (`aumu`), effect (`aufx`) or music effect (`aumf`). Windows keeps existing entries offline through edits and saves. Discovery, scanning, creation, placement, format priority and hosting for Audio Units are available only on macOS arm64. Check `formats.auv2` and `formats.auv3` in `list_plugin_hosts` before requesting a launch.

## Discover, validate and run

In the [Studio](studio.md), open **Settings → Plug-ins** and choose **Discover plug-ins**. Under **Pending scan**, check the registration and choose **Scan**. Wait for success before starting the plug-in. The steps below explain the same workflow through the API.

**Scan and start only Audio Units you trust.** Validation and hosting can execute code with your macOS account privileges. The separate worker isolates failures but provides no sandbox. The engine-launched desktop uses its verified connection. Other eligible local GUI and CLI requests require approval for each scan and launch. A saved project or cached scan grants no permission.

1. Request `discover_plugins` with the default search scope. This reads [Apple registration metadata](https://developer.apple.com/documentation/audiotoolbox/audio-components) without opening an instance. Explicit launch directories restrict discovery to file formats. Adding a folder for an Audio Unit is unsupported.
2. Poll `list_plugins` until `busy` is false. Check the format, name, vendor, `cid` and `fingerprint`. A class with `source: "module_info"` still needs validation. The `path` field holds a registry identifier such as `/AudioComponents/auv3/61756D756162436476656E64`. It cannot be opened as a file.
3. Pass the module's `id` and `fingerprint` to `scan_plugin`. The [probe](../engine/src/plugins/probe.rs) asks macOS to validate that registration. Check `scan.outcome` for `success` and ensure the module has no error. Matching cached successes also qualify. A timeout allows an explicit retry with a 60-second limit instead of 30 seconds.
4. Place the class with `edit_plugin_device` using the current revision, `action` set to `add`, the target track, format, `class_id` from `cid`, and fingerprint. Put an instrument first on a source track. Check `list_plugin_devices` for its instance ID and the new revision.
5. For a stopped instance, request `control_plugin_host` with that revision, instance and action `start`. Set `isolated` to true to start only this device. Poll `list_plugin_hosts` until idle and check the running generation. Starting and stopping leave project history unchanged. Exports require separate approval.

The [registration fingerprint](../engine/src/plugins/macos/registry.rs) is SHA-256 over a domain tag, format, type, subtype, manufacturer, flags, component version and name. **It covers metadata only.** An executable can change while the fingerprint stays the same. Verify the installation independently before trusting it. If the registration disappears, changes or becomes ambiguous, rediscover and validate it. A class ID has three nonzero eight-digit hexadecimal fields in type, subtype and manufacturer order. The format distinguishes generations even when these fields match. The identifier is `/AudioComponents/auv2/<CID>` or `/AudioComponents/auv3/<CID>`. Never pass it as a search folder.

## Audio, MIDI and automation

The [Rust host](../engine/src/plugins/host/audio_unit/mod.rs) uses AudioToolbox for both generations. It uses [asynchronous instantiation](https://developer.apple.com/documentation/audiotoolbox/audiocomponentinstantiate%28_%3A_%3A_%3A%29) for AUv3 and any component requiring it, servicing the control thread's run loop while waiting. Velto requests out-of-process loading for AUv3. Apple decides where the extension runs.

- Each bus must accept mono or stereo planar Float32 at the selected sample rate. The host supports up to 256 buses in each direction and requires a main output. Existing routing and memory limits still apply. Instrument inputs receive silence. An effect requires a main input.
- The [renderer](../engine/src/plugins/host/audio_unit/render.rs) uses blocks of up to 128 frames. Routed outputs share a sample timestamp for each segment. Instruments and music effects receive MIDI channel events, including expression through the shared MPE allocator. A discontinuity releases held notes and pedals and resets the unit. A failed reset prevents further processing.
- Use the host's parameter list. For instance `keys` and decimal parameter ID `7`, use `plugin:keys:auv2_7` or `plugin:keys:auv3_7`. Values are normalized to 0–1. The host reads up to 4096 global IDs and splits rendering at automation changes. Only parameters marked `automatable` accept curves. Native Audio Unit editor windows and ARA are unavailable.

## Save and restore

When `can_save_state` is true, use `control_plugin_host` with action `save_state`, the current revision, instance and generation. A verified change adds one [project history](plugin-history.md) step. The host prefers the document property and falls back to [class info](https://developer.apple.com/documentation/audiotoolbox/auaudiounit/fullstate). It stores a version 1 component property list of at most 64 MiB. Controller streams, mismatched preset identities and explicit external file references are rejected. Restore requires matching readback. Keep the previous saved state if verification fails.

## Verification scope

[Registry tests](../engine/src/plugins/macos/registry.rs), [simulated render tests](../engine/src/plugins/host/audio_unit/render/tests.rs) and [in-memory property list checks](../engine/src/plugins/host/audio_unit/state.rs) cover identification, rejection, event timing, routing, reset and state. These checks do not exercise installed components, native dialogs, device playback or extension services.
