# Discover VST2, VST3 and CLAP plug-ins on Windows x64

English | [中文](plugin-discovery.zh.md)

## Find a processor

**Scan and Rescan run native code with your Windows account privileges.** When the engine launches the desktop and verifies its connection, clicking **Discover plug-ins**, **Scan** or **Rescan** proceeds without another prompt. Check the module before clicking. The separate scan process limits the impact of crashes and timeouts but can access files and the network. A VST2 scan creates and closes one instance to identify the processor. VST3 and CLAP scans enumerate factories. None of these scans starts audio processing.

1. Open **Settings → Plug-ins** on the desktop launched by the engine. Check the enabled folders. You can add a folder for a specific format, disable a row, remove a custom folder or restore the starting list. **Discover plug-ins** saves pending folder edits, then reads files and matching cache entries without running plug-in code. Connected clients can see results including local paths. Opening a project or the manager starts no search.
2. Search by name, vendor, path or class ID. Expand a module to check its full path, SHA-256 fingerprint and processor class IDs. **Refresh list** reads the current results without touching plug-in files.
3. For a VST2 DLL, a CLAP file or a VST3 module without metadata, choose **Scan** only if you trust the module. **Rescan** repeats the native scan. Check **Problems** for failed entries. After replacing or removing files, choose **Discover plug-ins** again.
4. Open **Browser → Plug-ins** to [add an instrument or effect](studio.md). Double-click a processor to target the selected track. For an unknown type, choose how to use it.

## Choose search folders

By default Velto looks in the user’s `VST3` and `CLAP` folders under `%LOCALAPPDATA%\Programs\Common`, then these six system locations. Windows can relocate the [common folders](https://steinbergmedia.github.io/vst3_dev_portal/pages/Technical+Documentation/Locations+Format/Plugin+Locations.html). Velto also checks the semicolon-separated folders in `CLAP_PATH` for [CLAP](https://github.com/free-audio/clap/blob/main/include/clap/entry.h).

| Format | Typical system folders in search order |
| --- | --- |
| VST3 | `%CommonProgramFiles%\VST3` |
| CLAP | `%CommonProgramFiles%\CLAP` |
| VST2 | `%ProgramFiles(x86)%\VstPlugins`, `%CommonProgramFiles%\VST2`, `%ProgramFiles%\VstPlugins`, `%ProgramFiles%\Steinberg\VstPlugins` |

Any explicit plug-in folder option replaces the entire default list for that launch. Use `-Vst2Dir`, `-Vst3Dir` or `-ClapDir` with the launcher, or repeat `--vst2-dir`, `--vst3-dir` or `--clap-dir` on the [engine command](guide.md). Specify each format separately for a shared folder. Relative paths start in the launch directory. Launch options authorize static discovery in those folders for the session. Saved choices for a launch list apply only when that list matches and stay separate from normal preferences. Launch directory overrides apply to ordinary sessions. Managed participants cannot list or refresh the plug-in catalog. Use the verified desktop. A native scan can report `busy` in background or sleeping mode.

## Files and identity

In VST2 folders, Velto checks standalone `.dll` files for a direct x64 code export named `VSTPluginMain` or `main`. It skips x86 images and DLLs without a matching entry point, even in `VstPlugins`. A match only identifies a candidate. A successful scan reports one non-shell processor with a nonzero `uniqueID`. Its `cid` is the unsigned 32-bit value in eight uppercase hexadecimal digits. For example, `ABCD0001` gives `plugin_id` `vst2_ABCD0001`. Check the path and fingerprint separately. For standalone `.clap` files, a [factory scan](https://github.com/free-audio/clap/blob/main/include/clap/factory/plugin-factory.h) enumerates descriptors.

The engine walks subfolders, skips reparse points and treats each `.vst3` directory as one package. It checks the x64 DLL header of a standalone file or `Name.vst3\Contents\x86_64-win\Name.vst3`. For packages it reads [moduleinfo.json](https://steinbergmedia.github.io/vst3_dev_portal/pages/Technical+Documentation/VST+Module+Architecture/ModuleInfo-JSON.html) from `Contents\Resources`, falling back to `Contents` when absent. Missing metadata leaves a file available for scanning. Invalid metadata produces an entry diagnostic.

A module's `id` identifies its canonical path. Its `fingerprint` identifies the binary contents. A VST3 or CLAP module can supply several processors. For VST3, each processor's `cid` is a 32-digit uppercase hexadecimal [Windows VST3 UID](https://github.com/steinbergmedia/vst3_public_sdk/blob/master/source/vst/utility/uid.h). Only `Audio Module Class` entries appear. For CLAP 1.x, `cid` is the exact case-sensitive [descriptor ID](https://github.com/free-audio/clap/blob/main/include/clap/plugin.h). Velto accepts nonblank IDs of up to 256 UTF-8 bytes without control characters. For duplicate IDs within a format, fresh scan results take precedence over cached results, then metadata. Ties follow folder order and sorted directory traversal. Other copies remain visible under `duplicates`.

Each class has a `role` that helps you choose a slot. VST2 scans check for a MIDI instrument with no audio input or an effect with one stereo input. Velto reports `instrument` for the VST3 subcategory `Instrument` or CLAP feature `instrument`, and `effect` for VST3 `Fx` or CLAP `audio-effect`. VST3 subcategories come from module metadata or the extended factory. CLAP features come from the descriptor. Missing or conflicting hints, including older cache entries without a role, give `unknown`. A role cannot establish runtime compatibility. A class ID identifies neither a project instance nor a state version.

## Public operations

The GUI, [CLI and MCP](guide.md) share the operations in `describe`. Check `list_capabilities.plugin_discovery` for platform support. These operations leave the project revision and undo history unchanged.

| Operation | Arguments | Result |
| --- | --- | --- |
| `discover_plugins` | Optional `paths_version` | Start a static refresh without loading modules. The verified desktop sends the displayed folder version when searching from Settings. A mismatch returns `conflict` before discovery. |
| `scan_plugin` | `id`, `fingerprint` from the same entry | Request a fresh native scan of that module. The engine and child recheck the binary before loading. |
| `list_plugins` | None | Poll until `busy` is false. Check `discovered`, the job-level `error` and each entry in `modules`. |
| `set_plugin_paths` | `paths_version`, `paths`, optional `reset`, `discover` | Only the verified desktop can replace local folder preferences. Return the updated catalog and folder list. |

Only the verified desktop receives `search_paths` and `paths_version` from `list_plugins`. Send the current version and the complete list of up to 256 `{format, path, enabled}` rows. Omit the read-only `source` (`default`, `launch` or `custom`). Use absolute local folders below a drive root. Duplicate format and path pairs are invalid. `paths: []` disables all folders, including after restart. Add `reset: true` to that empty list to restore the defaults or launch list. `discover: true` starts a static refresh after saving. On `busy`, wait for the job. On `conflict`, reload the list and reconcile changes before retrying.

Access depends on the request.

- The engine verifies each desktop connection, including reconnects, through a private pipe inherited at launch. Only direct requests on that connection skip the desktop prompt. Client labels, catalog entries, projects, layouts and nested actions cannot grant this permission.
- A separately started GUI or the CLI can prompt locally for access to the default folders for this session. Each native scan from either requires fresh confirmation. A search from the verified desktop leaves this permission unchanged. For other clients, saved choices can only narrow the original search. Only a desktop search includes enabled custom folders.
- MCP and ordinary remote clients can list results and refresh folders authorized at launch or through the session prompt. Supplying `paths_version` returns `forbidden` even for approved folders. Without that field, unauthorized searches and all native scans return `denied`. The Node client reads results with `listPlugins()`. Scripts with `plugins.read` receive an immutable `ctx.plugins` snapshot.

While a job runs, replies have `busy: true` and an empty `modules` array. A second job returns `busy`. Unsupported platforms return `unsupported` and unknown or stale scan arguments on an authorized request return `invalid`.

Each entry has `format` (`vst2`, `vst3` or `clap`), `path`, `id`, `fingerprint`, `source` (`file`, `module_info`, `factory` or `cache`), `classes` (`cid`, `plugin_id`, `name`, `vendor`, `role`), `duplicates` and `error`. An unavailable binary has a null fingerprint. A crash or a 10-second timeout affects only the scanned entry. Static discovery checks up to 100,000 paths, 8,192 modules and 16,384 class records. Each module allows up to 4,096 classes and 4 MiB of metadata.

The engine caches scan results and failures for all three formats beside the active settings file, for example in `settings.vst3-cache-v1` for `settings.json`. A refresh checks the path and binary fingerprint before reuse. Factories that mark their classes discardable are enumerated only on request and their results are never cached. To clear cached results, close the engine and remove its cache directory.
