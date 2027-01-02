# Opening Studio read every plug-in binary

English | [中文](6396a8ad-715a-49d1-b217-cdc6804912f4-windows-startup-catalog.zh.md)

## Why startup repeated discovery

Restoring a [saved device after restart](2bbec8a1-febd-446f-932c-be801161fbbb-cold-plugin-catalog.md) used to require a static search. Both the first catalog request and opening a stopped device could ask for it. The engine walked the enabled folders and hashed each candidate binary before consulting its [native scan record](b78bd19c-754f-41e4-9499-6230382ba15a-scan-cache-role.md). Static discovery ran no plug-in code. Even a cache hit required reading the binary. This startup work could still be running when the user [closed Studio](9f33b0fb-e019-45fb-8f0f-0423075d4a0c-plugin-catalog-exit.md).

## Requirement change

The user chose to make background change detection optional on Windows x64. [Check for plug-in changes at startup](../plugin-discovery.md) defaults to off. The [desktop](../../ui/src/plugins.rs) and [device queue](../../ui/src/plugin_launch.rs) share one versioned request. A completed empty catalog counts as a result. Reconnecting or trying to open a missing device must not trigger another full search.

## Persistence and verification

The [engine](../../engine/src/plugins/index.rs) keys static results by settings path, launch scope and enabled roots with their formats. It restores only entries in scope and reads matching scan records separately. It checks project references by format, class and fingerprint before the optional folder walk. While the check runs, the browser can show cached rows but cannot place them. The [worker](../../engine/src/plugins/host/worker/binaries.rs) still verifies the file before loading it. An index cannot authorize native execution.

When checks are enabled, compare [file identity and change information](../../engine/src/plugins/index/files.rs) for the binary and both VST3 metadata locations. Inspect new, changed or uncertain candidates and drop removed entries. Manual discovery requests a full refresh. Old scan records cannot reconstruct the paths on their own. With checks off and no usable index, run discovery once to populate it. If a folder is temporarily inaccessible, the current results exclude unavailable entries. A partial search must not replace a readable index. A failed index write leaves the current results usable. After receiving a preview, Studio polls for completion without transferring the same rows again.

## Verification and limits

The [index tests](../../engine/src/plugins/index/tests.rs) count folder walks and fingerprint reads on temporary files. The [folder tests](../../ui/src/plugins/folders.rs) exercise saving the preference, version conflicts, permissions and reconnection. They do not measure startup time on a real collection.
