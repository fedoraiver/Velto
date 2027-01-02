# RC-20 reports the wrong binary location during VST3 startup

English | [中文](17f282ea-1cea-45cb-bd68-f08d1066c32a-vst3-loader-path.zh.md)

## Trigger and cause

Two attempts to start RC-20 Retro Color v2 VST3 on Windows timed out after 120 seconds each. The `[lua main] Wrong binary location` dialog showed `\\?\C:\Program Files\Common Files\VST3\` as the running directory. The installer expected `C:\Program Files\Common Files\VST3\`.

[Discovery](../../engine/src/plugins/discovery.rs) canonicalizes module paths. The [worker](../../engine/src/plugins/host/worker/rack.rs) passed the locked binary path through the [native API](../../engine/src/plugins/host/native.rs) to [Device::load](../../engine/src/plugins/host/native/bridge.cpp). The bridge forwarded the verbatim prefix to `Module::create`. On Windows the VST3 SDK's `loadAsDll` passes that spelling to `LoadLibraryW`, exposing the prefix to the plug-in.

## Correction and checks

Only the Windows call to `Module::create` uses the [loader path check](../../engine/src/plugins/host/native/loader_path.h). The DOS spelling must fit below `MAX_PATH` in UTF-16 code units, use an absolute fixed-drive path and resolve back to the exact original spelling. Both open handles must identify a regular file with one link, the same nonzero volume serial number and the same nonzero 128-bit file ID. Keep the original input on any uncertainty, including other namespaces, aliases, streams and components ending in a dot or space.

The project and catalog retain their original paths and fingerprints. The [worker](../../engine/src/plugins/host/worker/binaries.rs) retains the file and directory locks and checks the loaded module using the original path. See also [Windows project paths expose the extended-length prefix](63c8e0fc-302f-4878-a537-3065d3e7b453-windows-path-display.md) for the separate display rules.

At integration commit `fea694e1`, [velto_vst3_loader_path_test](../../engine/src/plugins/host/native/loader_path_test.cpp) exited with code 0 on Windows x64 in MSVC Release. It checked path rules, mismatched IDs, both spellings of the locked test executable and lookup of an already loaded DLL by its extended path.

With the same Rust engine from `615610bf` and the rebuilt bridge, the first RC-20 rerun (`case0136`) completed in 14.72 seconds without opening the editor. That time includes MCP placement, CLI approval, loading, a delayed MCP status check, stopping and removal. The original-path check passed without moving the plug-in. Stop returned without error.

In a second run with the same bridge, MCP reported `opened` for the RC-20 editor. The host was still running 10 seconds later. The stop request returned an I/O timeout. Subsequent device removal succeeded. The cause of the stop timeout, the vendor's internal path comparison and compatibility with other plug-ins remain unverified.
