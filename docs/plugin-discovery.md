# Discover VST2, VST3 and CLAP plug-ins on Windows x64

English | [中文](plugin-discovery.zh.md)

For [AUv2 and AUv3](audio-units.md), use default discovery on macOS arm64. A registration can show a processor name while still awaiting a scan. Explicit launch folders exclude Audio Units. Windows keeps existing instances offline and offers no Audio Unit search or placement.

## Find a processor

**Every native scan runs code with your Windows account privileges.** On the verified desktop launched by the engine, discovery and scans proceed without another prompt. Check every module before starting a batch. Each scan runs in a separate process that limits the impact of crashes and timeouts but can access files and the network. A VST2 scan creates and closes one instance to identify the processor. VST3 and CLAP scans enumerate factories. None of these scans starts audio processing.

1. On the desktop launched by the engine, open **Settings → Plug-ins**. Check the enabled folders. You can add a folder for a specific format, disable a row, remove a custom folder or restore the starting list. Choose **Discover plug-ins** to build or refresh the catalog. Discovery reads files and matching scan records without running plug-in code. Clients with catalog access can see local paths.
2. Search by name, vendor, path or class ID. Expand a module to check its full path, SHA-256 fingerprint and processor class IDs. **Refresh list** reads the current results without touching plug-in files.
3. For a trusted VST2 DLL, CLAP file or VST3 module without metadata, choose **Scan**. Use **Rescan** to repeat a native scan, including a cached failure. To scan several modules, filter the list and review the pending modules first. After replacing or removing files, choose **Discover plug-ins** again.
4. Open **Plug-ins** in **Browser** to [add an instrument or effect](studio.md). Double-click a processor to target the selected track. For an unknown type, choose how to use it.

## Choose what happens at startup

On a new connection, the verified desktop needs discovery permission, at least one enabled folder and a current folder list with no unsaved edits. It requests restoration only if the catalog is empty, idle, free of errors and has never been populated or checked.

On Windows x64, **Check for plug-in changes at startup** is off by default. Select it under **Settings → Plug-ins** and choose **Save folders** to enable it. Saving just the checkbox leaves the current results in place. Changing folders and saving, restoring defaults or choosing **Discover plug-ins** requests a full static refresh.

- **Off.** Studio restores the saved list for the enabled folders without walking them. It gives priority to checking modules that match a saved project device by format, class ID and fingerprint. An unrelated entry can be out of date until you refresh. If this is your first start or an upgrade without a matching index, choose **Discover plug-ins** once. Valid scan records still apply.
- **On.** Studio also checks for new, changed and removed files in the background. The first check builds the index. Later checks reuse unchanged metadata when file identity and change information are reliable. They inspect new or changed files and recheck uncertain ones.

Reconnecting to the same engine reuses its results, even an empty list. A native scan still requires an explicit request. Restoring a list never grants permission to run a plug-in. The host checks the pinned identity and file fingerprint again before loading it.

## Choose a format for a new device

The Browser, track and mixer slots, Inspector and module network show one row per grouped product without a format label. Set **Settings → Plug-ins → Format priority** to choose which available format to use first. **Reset order** restores VST3, then CLAP, then VST2. Searching for a format, path or class ID finds the group and keeps this order. If the VST3 bridge is missing, Velto tries the next available format. Settings lists scans and errors separately for each format.

1. Velto checks the module error, then the class ID and binary fingerprint, then host availability from `list_plugin_hosts`. Hover over a disabled row to see the reason. If the host check fails, refresh the list. Look under **Unavailable plug-in modules** for errors without a class.
2. Select the product. Placement rechecks the exact format, class ID and fingerprint. If that choice becomes unavailable during a drag, choose again. Grouping and changes in availability never migrate existing instances or their saved state.

To test VST3, put it first and confirm the new device's format in **Inspector → Plug-in devices**. To require a specific build with no fallback, use [`edit_plugin_device`](plugin-history.md) with `action: "add"`, the current revision and target track. Supply `format: "vst3"`, the class's `cid` as `class_id` and the same module's `fingerprint` from `list_plugins`.

Grouping requires unique class IDs within each format and an exact match on nonblank vendor, full product name and known role. Velto recognizes a VST3 replacement when the complete UID matches the VST2 ID and encoded ASCII name. For products with independent IDs, including CLAP, the picker also groups matches when the module filenames agree apart from the extension and each format has a single candidate. A unique VST2 and VST3 pair can have different filenames if the VST3 ID embeds the full VST2 code in a recognized layout. Conflicting processor IDs and manual links block this inference. If names still coincide, compare the vendors and class IDs.

To link versions yourself, open **Plug-ins** in **Settings** and choose **Group plug-in formats**. Check the product and version. Hover over each class ID to check the path. Select one ID per format for at least two formats, then click **Link selected formats**. Use **Remove mapping** to undo a manual link. A link can extend an automatic pair. Duplicate IDs, conflicting links or mismatched metadata leave the affected choices separate. If a mapped format is missing, the remaining matches can still form a group of two or more.

## From a catalog entry to an editor

A scan identifies processors. It cannot tell you whether a specific instance will run or offer a native view. On the verified desktop, check **Plug-ins** in **Settings** before placing an unfamiliar processor. By default, adding or replacing a fingerprinted catalog device also requests an isolated start and opens its [plug-in wrapper](plugin-wrapper.md). Disable automatic startup before placement to keep both steps manual. Turning off only automatic opening still allows the worker to load code.

If the class is listed but the device will not start, compare its format, class ID and saved fingerprint with the catalog. Rediscovery or a rescan leaves the project pin unchanged. Check `list_plugin_hosts` for the individual format and its diagnostics. For VST3, a missing or incompatible [bridge](plugin-host.md) can prevent hosting even when discovery succeeds. For a running device, check `editor_supported` before requesting a native view. Use **Parameters** when the host reports no editor.

## Scan pending modules

Each native scan has a **30-second** limit. Only an explicit scan of a module whose last result was `timeout` gets **60 seconds**. Startup and static discovery never retry a scan. Use **Rescan** for one trusted module, including after a crash or other failure.

For a batch, open **Plug-ins** in **Settings** on the verified desktop. Filter the list and check the count on the button before clicking.

- **Scan visible pending modules** includes only **Pending scan** entries with an ID and fingerprint but no classes or duplicates from static discovery (`file` or `module_info`). A metadata error can leave a module pending. Previous native results (`factory` or `cache`) are excluded.
- **Retry visible timeouts** includes only matching `factory` or `cache` failures with an ID, fingerprint and `scan.outcome` of `timeout`. Clear **Pending scan** to see them. Crashes, unsupported layouts and other failures stay out of this batch.

Both buttons capture all matching targets, including rows outside the viewport. Changing the filter or closing Settings leaves the batch running. The desktop rechecks each target, sends one `scan_plugin` at a time and polls `list_plugins` while busy. **Cancel scan** stops further scan requests and asks the engine to stop the current scan. You can also cancel a single scan. If the engine accepts cancellation before it begins committing the result, it stops the scanner and preserves the previous catalog and cache entry. Completed results stand.

- Expand **Scan timeouts**, **Unexpected scanner exits**, **Unsupported layouts** or **Scan failures** for paths and diagnostics. A module error or **No processors found** counts as a failure and the batch continues. **Scan complete** can include failures.
- **Scan stopped** means the desktop could not continue, for example because the engine rejected a request or the next module changed. Check the reason, refresh the list and review the remaining targets before starting another batch.
- Choose **Problems** to see errors, **Cannot scan** entries missing an ID or fingerprint, and scans that returned neither processors nor duplicates. A module can appear under both **Problems** and **Pending scan**.

## Choose search folders

By default, Velto checks `VST3` and `CLAP` under `%LOCALAPPDATA%\Programs\Common` for the current user. It then checks the six system locations below. Windows can relocate the [common folders](https://steinbergmedia.github.io/vst3_dev_portal/pages/Technical+Documentation/Locations+Format/Plugin+Locations.html). Velto also checks the semicolon-separated folders in `CLAP_PATH` for [CLAP](https://github.com/free-audio/clap/blob/main/include/clap/entry.h).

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

Each class has a `role` that helps you choose a slot. VST2 scans check instrument identity, MIDI reception and audio pins separately. An instrument can accept audio as well as MIDI, and a MIDI-capable effect can remain an effect. Velto reports `instrument` for the VST3 subcategory `Instrument` or CLAP feature `instrument`, and `effect` for VST3 `Fx` or CLAP `audio-effect`. VST3 subcategories come from module metadata or the extended factory. CLAP features come from the descriptor. When hints are missing or conflict, the scanner records `unknown`. When an older, unversioned cache entry omits a class's `role`, Velto keeps the verified class and reports `unknown`. The current cache format and public protocol require `role`. A role cannot establish runtime compatibility. A class ID identifies neither a project instance nor a state version.

## Public operations

The GUI, [CLI and MCP](guide.md) share the operations in `describe`. Check `list_capabilities.plugin_discovery` for platform support. These operations leave the project revision and undo history unchanged.

| Operation | Arguments | Result |
| --- | --- | --- |
| `discover_plugins` | Optional `paths_version`, `startup` | A full static refresh by default. Only the verified Windows x64 desktop can send `startup: true`. It must include the displayed `paths_version`. The engine applies the saved startup preference. A stale version returns `conflict`. |
| `scan_plugin` | `id`, `fingerprint` from the same entry | Request one native scan. Save the `scan_id` returned only in the acceptance reply. The engine and child recheck the binary before loading. |
| `cancel_plugin_scan` | `scan_id` | Request cancellation on the same direct local GUI or CLI connection. Poll `list_plugins` until idle even after `cancelled: true`. |
| `list_plugins` | Optional `include_preview` on Windows x64 | Poll until `busy` is false. Check `discovered`, the job-level `error` and each entry in `modules`. |
| `set_plugin_paths` | `paths_version`, `paths`, optional `reset`, `discover`, `check_on_startup` | Only the verified desktop can replace local folder preferences. On Windows x64, omit `check_on_startup` to keep the current setting. Return the updated catalog and folder list. |

Only the verified desktop receives `search_paths`, `paths_version` and `can_discover` from `list_plugins`. On Windows x64 it also receives `check_on_startup`. The preference applies across folder lists in this settings file and contributes to `paths_version`. In a managed session, only the verified desktop can list or refresh the catalog. It needs project-wide `plugins` to list entries and project-wide `files` as well to search, change folders, scan or cancel. The engine checks access again on each request.

Send the current version and the complete list of up to 256 `{format, path, enabled}` rows. Omit the read-only `source` (`default`, `launch` or `custom`). Use absolute local folders below a drive root. Duplicate format and path pairs are invalid. `paths: []` disables all folders, including after restart. Add `reset: true` to that empty list to restore the defaults or launch list. `discover: true` starts a static refresh after saving. On `busy`, wait for the job. On `conflict`, reload the list and reconcile changes before retrying.

Access depends on the request.

- The engine verifies each desktop connection, including reconnects, through a private pipe inherited at launch. Only direct requests on that connection skip the desktop prompt. Client labels, catalog entries, projects, layouts and nested actions cannot grant this permission.
- A separately started GUI or the CLI can prompt locally for access to the default folders for this session. Each native scan from either requires fresh confirmation. A search from the verified desktop leaves this permission unchanged. For other clients, saved choices can only narrow the original search. Only a desktop search includes enabled custom folders.
- MCP and ordinary remote clients can list results and refresh folders authorized at launch or through the session prompt. Supplying `paths_version` returns `forbidden` even for approved folders. Without that field, unauthorized searches and all native scans return `denied`. The Node client reads results with `listPlugins()`. Scripts with `plugins.read` receive an immutable `ctx.plugins` snapshot.

While `busy: true`, keep polling. On Windows x64, send `include_preview: true` with `list_plugins` to see read-only rows in `modules` during a startup check. After receiving them, omit the option to avoid transferring the same rows again. Ordinary polls return an empty list while busy and the full result on completion. Another startup request reuses the current job. Other concurrent jobs return `busy`. Unsupported platforms return `unsupported` and unknown or stale scan arguments on an authorized request return `invalid`. Acceptance can precede local confirmation. If permission is refused, check the job-level `error`.

Another connection, even after reconnecting, receives `denied` if it tries to cancel an active scan. MCP and ordinary remote clients cannot cancel scans. On the initiating connection, `cancelled: false` means there was no active scan, the ID did not match, cancellation was already requested or the result was already committing. A scan ID cannot cancel static discovery or a later scan of the same file.

## Read scan results

Each entry has `format` (`vst2`, `vst3` or `clap`), `path`, `id`, `fingerprint`, `source` (`file`, `module_info`, `factory` or `cache`), `classes` (`cid`, `plugin_id`, `name`, `vendor`, `role`), `duplicates` and `error`. An unavailable binary has a null fingerprint. Static discovery checks up to 100,000 paths, 8,192 modules and 16,384 class records. Each module allows up to 4,096 classes and 4 MiB of metadata.

Only native results include `scan`. A timeout or crash affects the scanned entry. Check the module's `error` even if `classes` contains a name.

| Field in `scan` | Meaning |
| --- | --- |
| `outcome` | `success`, `timeout`, `crash` (unexpected exit), `unsupported_layout` or `failed`. A successful enumeration can still return no processors. |
| `stage` | Last observed stage, one of `starting`, `verifying`, `loading`, `initializing`, `factory`, `enumerating`, `checking_layout`, `closing`, `unloading`, `finalizing`, `exiting` or `complete`. The stage alone cannot identify the cause of a failure. |
| `elapsed_ms`, `limit_ms` | Measured scan time and the limit for that attempt, in milliseconds. |
| `declared_io` | Raw VST2 channel counts in `inputs` and `outputs` when reported. Zero is a measured count. |

Older cache records can identify a timeout without recording a stage. Missing stages, times, limits and channel declarations are `null` (unknown). Only a new authorized scan can supply missing native observations.

After a VST2 scan finishes checking the class, `closing` means the scanner is closing the instance. It reports `unloading` after close returns and `finalizing` after releasing the module. At `exiting`, the engine has seen a reply line but still needs a normal exit before the deadline. Even a complete reply cannot turn a timeout or crash into a success. Older VST2 scans reported `unloading` for this whole sequence.

For VST2, input counts may be zero and output counts must be positive. Negative counts are invalid. Pair adjacent pins in each direction, counting a lone last pin as one mono bus. A successful scan provides an offline layout estimate. The [worker](plugin-host.md) still checks the actual buses, instrument role, MIDI support and buffer budget at launch.

An old refusal for channel limits or instrument audio inputs still blocks placement and startup, even with a valid or missing declaration. In **Settings**, open **Plug-ins** and choose **Revalidate** for each trusted module. Velto never runs a new native scan automatically. A suggested alternative format requires a verified product match and current host support. Select it explicitly to switch.

A failed scan can retain the VST2 identity reported before the layout check or class information from VST3 package metadata. Classes on a module with an error are for display only. They cannot displace a usable duplicate, be placed from the catalog or resolve a host request. The engine also rejects a new pin to a known unsupported VST2 layout on add, place or replace. Existing instances, undo and unpinned offline placeholders remain available.

## Reuse cached results

The engine caches native results and failures for all three formats beside the active settings file. The cache version is independent of the Velto build. Keep the same settings path across updates. A refresh checks the format, canonical path ID and binary fingerprint separately for each module. Replacing one binary leaves the other cache entries usable. A file without usable class information may need a manual scan.

The Windows index stores static metadata separately from native scan records. Its scope includes the settings path, launch folders and enabled search roots with their formats. Without a desktop, automatic restoration on Windows requires explicit launch folders and excludes desktop-only custom folders.

If a factory marks its classes as discardable, Velto lists them only on request and never caches the results. To clear cached results, close the engine and remove its cache directory.
