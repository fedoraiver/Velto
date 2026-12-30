# Discover VST2, VST3 and CLAP plug-ins on Windows x64

English | [中文](plugin-discovery.zh.md)

## Find a processor

**Every native scan runs code with your Windows account privileges.** On the verified desktop launched by the engine, discovery and scans proceed without another prompt. Check every module before starting a batch. Each scan runs in a separate process that limits the impact of crashes and timeouts but can access files and the network. A VST2 scan creates and closes one instance to identify the processor. VST3 and CLAP scans enumerate factories. None of these scans starts audio processing.

1. Open **Settings → Plug-ins** on the desktop launched by the engine. Check the enabled folders. You can add a folder for a specific format, disable a row, remove a custom folder or restore the starting list. On connection, an authorized desktop requests one background search if the catalog is empty, idle, free of errors and has never been searched. At least one folder must be enabled, and the folder list must be current with no unsaved changes. **Save folders**, **Restore defaults** and **Discover plug-ins** refresh the enabled folders. These searches read files and matching cache entries without running plug-in code. Clients with catalog access can see local paths.
2. Search by name, vendor, path or class ID. Expand a module to check its full path, SHA-256 fingerprint and processor class IDs. **Refresh list** reads the current results without touching plug-in files.
3. For a trusted VST2 DLL, CLAP file or VST3 module without metadata, choose **Scan**. Use **Rescan** to repeat a native scan, including a cached failure. To scan several modules, filter the list and review the pending modules first. After replacing or removing files, choose **Discover plug-ins** again.
4. Open **Browser → Plug-ins** to [add an instrument or effect](studio.md). Double-click a processor to target the selected track. For an unknown type, choose how to use it.

## From a catalog entry to an editor

A scan identifies processors. It cannot tell you whether a specific instance will run or offer a native view. On the verified desktop, check **Settings → Plug-ins** before placing an unfamiliar processor. By default, adding or replacing a fingerprinted catalog device also requests an isolated start and opens its [plug-in wrapper](plugin-wrapper.md). Disable automatic startup before placement to keep both steps manual. Turning off only automatic opening still allows the worker to load code.

If the class is listed but the device will not start, compare its format, class ID and saved fingerprint with the catalog. Rediscovery or a rescan leaves the project pin unchanged. Check `list_plugin_hosts` for the individual format and its diagnostics. For VST3, a missing or incompatible [bridge](plugin-host.md) can prevent hosting even when discovery succeeds. For a running device, check `editor_supported` before requesting a native view. Use **Parameters** when the host reports no editor.

## Scan pending modules

In **Settings → Plug-ins**, choose **Pending scan** to see files with a module ID and fingerprint but no processor classes or duplicates from static discovery (`file` or `module_info`). A metadata error can leave a module pending. Results from a previous scan (`factory` or `cache`) never enter the batch.

On the verified desktop, narrow the list by path and check the count on **Scan visible pending modules**. Clicking it fixes the batch to all pending matches, including rows outside the viewport. Changing the filter or closing Settings leaves the batch running. The desktop sends one `scan_plugin` request at a time and polls `list_plugins` while the engine is busy. **Cancel scan** prevents further requests to scan modules and lets the current scan finish.

- Expand **Scan failures** to see paths and errors. A module error or **No processors found** counts as a failure and the batch continues. **Scan complete** can include failures.
- **Scan stopped** means the desktop could not continue, for example because the engine rejected a request or the next module changed. Check the reason, refresh the list and review the remaining targets before starting another batch.
- Choose **Problems** to see errors, **Cannot scan** entries missing an ID or fingerprint, and scans that returned neither processors nor duplicates. A module can appear under both **Problems** and **Pending scan**.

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

When walking folders, the engine skips reparse points such as directory junctions. A linked search root or a linked entry ending in `.dll`, `.vst3` or `.clap` appears under **Problems** with `Linked paths are not scanned` and no fingerprint. Other links, such as junctions to support folders, are omitted. To search a linked folder's contents, add the actual folder directly.

The engine treats each `.vst3` directory as one package. It checks the x64 DLL header of a standalone file or `Name.vst3\Contents\x86_64-win\Name.vst3`. For packages it reads [moduleinfo.json](https://steinbergmedia.github.io/vst3_dev_portal/pages/Technical+Documentation/VST+Module+Architecture/ModuleInfo-JSON.html) from `Contents\Resources`, falling back to `Contents` when absent. Missing metadata leaves a file available for scanning. Invalid metadata produces an entry diagnostic.

A module's `id` identifies its canonical path. Its `fingerprint` identifies the binary contents. A VST3 or CLAP module can supply several processors. For VST3, each processor's `cid` is a 32-digit uppercase hexadecimal [Windows VST3 UID](https://github.com/steinbergmedia/vst3_public_sdk/blob/master/source/vst/utility/uid.h). Only `Audio Module Class` entries appear. For CLAP 1.x, `cid` is the exact case-sensitive [descriptor ID](https://github.com/free-audio/clap/blob/main/include/clap/plugin.h). Velto accepts nonblank IDs of up to 256 UTF-8 bytes without control characters. For duplicate IDs within a format, fresh scan results take precedence over cached results, then metadata. Ties follow folder order and sorted directory traversal. Other copies remain visible under `duplicates`.

Each class has a `role` that helps you choose a slot. VST2 scans check for a MIDI instrument with no audio input or an effect with one stereo input. Velto reports `instrument` for the VST3 subcategory `Instrument` or CLAP feature `instrument`, and `effect` for VST3 `Fx` or CLAP `audio-effect`. VST3 subcategories come from module metadata or the extended factory. CLAP features come from the descriptor. When hints are missing or conflict, the scanner records `unknown`. When an older, unversioned cache entry omits a class's `role`, Velto keeps the verified class and reports `unknown`. The current cache format and public protocol require `role`. A role cannot establish runtime compatibility. A class ID identifies neither a project instance nor a state version.

## Public operations

The GUI, [CLI and MCP](guide.md) share the operations in `describe`. Check `list_capabilities.plugin_discovery` for platform support. These operations leave the project revision and undo history unchanged.

| Operation | Arguments | Result |
| --- | --- | --- |
| `discover_plugins` | Optional `paths_version` | Start a static refresh without loading modules. The verified desktop sends the displayed folder version when searching from Settings. A mismatch returns `conflict` before discovery. |
| `scan_plugin` | `id`, `fingerprint` from the same entry | Request a fresh native scan of that module. The engine and child recheck the binary before loading. |
| `list_plugins` | None | Poll until `busy` is false. Check `discovered`, the job-level `error` and each entry in `modules`. |
| `set_plugin_paths` | `paths_version`, `paths`, optional `reset`, `discover` | Only the verified desktop can replace local folder preferences. Return the updated catalog and folder list. |

Only the verified desktop receives `search_paths`, `paths_version` and `can_discover` from `list_plugins`. In a managed session, only the verified desktop can list or refresh the catalog. It needs project-wide `plugins` to list entries and project-wide `files` as well to search. The engine checks access again on each request.

Send the current version and the complete list of up to 256 `{format, path, enabled}` rows. Omit the read-only `source` (`default`, `launch` or `custom`). Use absolute local folders below a drive root. Duplicate format and path pairs are invalid. `paths: []` disables all folders, including after restart. Add `reset: true` to that empty list to restore the defaults or launch list. `discover: true` starts a static refresh after saving. On `busy`, wait for the job. On `conflict`, reload the list and reconcile changes before retrying.

Access depends on the request.

- The engine verifies each desktop connection, including reconnects, through a private pipe inherited at launch. Only direct requests on that connection skip the desktop prompt. Client labels, catalog entries, projects, layouts and nested actions cannot grant this permission.
- A separately started GUI or the CLI can prompt locally for access to the default folders for this session. Each native scan from either requires fresh confirmation. A search from the verified desktop leaves this permission unchanged. For other clients, saved choices can only narrow the original search. Only a desktop search includes enabled custom folders.
- MCP and ordinary remote clients can list results and refresh folders authorized at launch or through the session prompt. Supplying `paths_version` returns `forbidden` even for approved folders. Without that field, unauthorized searches and all native scans return `denied`. The Node client reads results with `listPlugins()`. Scripts with `plugins.read` receive an immutable `ctx.plugins` snapshot.

While a job runs, replies have `busy: true` and an empty `modules` array. A second job returns `busy`. Unsupported platforms return `unsupported` and unknown or stale scan arguments on an authorized request return `invalid`.

Each entry has `format` (`vst2`, `vst3` or `clap`), `path`, `id`, `fingerprint`, `source` (`file`, `module_info`, `factory` or `cache`), `classes` (`cid`, `plugin_id`, `name`, `vendor`, `role`), `duplicates` and `error`. An unavailable binary has a null fingerprint. A crash or a 10-second timeout affects only the scanned entry. Static discovery checks up to 100,000 paths, 8,192 modules and 16,384 class records. Each module allows up to 4,096 classes and 4 MiB of metadata.

The engine caches scan results and failures for all three formats beside the active settings file, for example in `settings.vst3-cache-v1` for `settings.json`. The cache version is independent of the Velto build. Keep the same settings path across updates. For example, `-Settings C:\Music\Studio.json` selects `C:\Music\Studio.vst3-cache-v1`. A refresh checks the format, canonical path ID and binary fingerprint separately for each module. Replacing one binary leaves the other cache entries usable. A file without usable class information may need a manual scan.

Without a desktop, the engine only restores the catalog automatically when you supply explicit plug-in folders and the settings profile already has a cache directory. This search respects disabled rows and excludes desktop-only custom folders.

Factories that mark their classes discardable are enumerated only on request and their results are never cached. To clear cached results, close the engine and remove its cache directory.
