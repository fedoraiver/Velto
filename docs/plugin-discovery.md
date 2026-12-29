# Discover VST3 and CLAP plug-ins on Windows x64

English | [中文](plugin-discovery.zh.md)

## Find a processor

**Scan and Rescan run native code with your Windows account privileges.** When the engine launches the desktop and verifies its connection, clicking **Discover plug-ins**, **Scan** or **Rescan** proceeds without another prompt. Check the module before clicking. The separate scan process limits the impact of crashes and timeouts but can access files and the network. Factory enumeration creates no processor instances and starts no audio.

1. Open **Settings → Plug-ins** and choose **Discover plug-ins**. The engine reads files and matching cache entries without running plug-in code. Connected clients can see the results, including local paths. Opening a project or the manager starts no search.
2. Search by name, vendor, path or class ID. Expand a module to check its full path, SHA-256 fingerprint and processor class IDs. **Refresh list** reads the current results without touching plug-in files.
3. For a CLAP file or a VST3 module without metadata, choose **Scan** only if you trust the module. **Rescan** repeats the factory scan. Check **Problems** for failed entries. After replacing or removing files, choose **Discover plug-ins** again.
4. Open **Browser → Plug-ins** to [add an instrument or effect](studio.md). Double-click a processor to target the selected track. For an unknown type, choose how to use it.

## Files and identity

By default Velto checks the [Windows user and system locations](https://steinbergmedia.github.io/vst3_dev_portal/pages/Technical+Documentation/Locations+Format/Plugin+Locations.html) in that order, normally `%LOCALAPPDATA%\Programs\Common\VST3` and `%CommonProgramFiles%\VST3`. To limit a session to specific folders, append `--vst3-dir "D:\My VST3"` to the [engine command](guide.md). Repeat the option for additional folders. These options replace the defaults and authorize static discovery there for the session. Relative paths start in the launch directory.

For [CLAP](https://github.com/free-audio/clap/blob/main/include/clap/entry.h), the defaults also include the sibling `CLAP` directories and the semicolon-separated folders in `CLAP_PATH`. With any explicit folder option, only the specified pairs of format and folder are searched. Use `--clap-dir "D:\My CLAP"` for CLAP. Repeat both options for a shared directory. Discovery checks standalone `.clap` files. A [factory scan](https://github.com/free-audio/clap/blob/main/include/clap/factory/plugin-factory.h) enumerates their descriptors.

The engine walks subfolders, skips reparse points and treats each `.vst3` directory as one package. It checks the x64 DLL header of a standalone file or `Name.vst3\Contents\x86_64-win\Name.vst3`. For packages it reads [moduleinfo.json](https://steinbergmedia.github.io/vst3_dev_portal/pages/Technical+Documentation/VST+Module+Architecture/ModuleInfo-JSON.html) from `Contents\Resources`, falling back to `Contents` when absent. Missing metadata leaves a file available for scanning. Invalid metadata produces an entry diagnostic.

A module's `id` identifies its canonical path. Its `fingerprint` identifies the binary contents. A module can supply several processors. For VST3, each processor's `cid` is a 32-digit uppercase hexadecimal [Windows VST3 UID](https://github.com/steinbergmedia/vst3_public_sdk/blob/master/source/vst/utility/uid.h). Only `Audio Module Class` entries appear. For CLAP 1.x, `cid` is the exact case-sensitive [descriptor ID](https://github.com/free-audio/clap/blob/main/include/clap/plugin.h). Velto accepts nonblank IDs of up to 256 UTF-8 bytes without control characters. For duplicate IDs within a format, fresh factory results take precedence over cached results, then metadata. Ties follow folder order and sorted directory traversal. Other copies remain visible under `duplicates`.

Each class has a `role` that helps you choose a slot. Velto reports `instrument` for the VST3 subcategory `Instrument` or CLAP feature `instrument`, and `effect` for VST3 `Fx` or CLAP `audio-effect`. VST3 subcategories come from module metadata or the extended factory. CLAP features come from the descriptor. Missing or conflicting hints, including older cache entries without a role, give `unknown`. A role cannot establish runtime compatibility. A class ID identifies neither a project instance nor a state version.

## Public operations

The GUI, [CLI and MCP](guide.md) share the operations in `describe`. Check `list_capabilities.plugin_discovery` for platform support. These operations leave the project revision and undo history unchanged.

| Operation | Arguments | Result |
| --- | --- | --- |
| `discover_plugins` | None | Start a static refresh. The engine reads files and reuses matching cache entries without loading modules. |
| `scan_plugin` | `id`, `fingerprint` from the same entry | Request one fresh [factory enumeration](https://github.com/steinbergmedia/vst3_pluginterfaces/blob/master/base/ipluginbase.h). The engine and child recheck the binary before loading. |
| `list_plugins` | None | Poll until `busy` is false. Check `discovered`, the job-level `error` and each entry in `modules`. |

Access depends on the request.

- The engine verifies each desktop connection, including reconnects, through a private pipe inherited at launch. Only direct requests on that connection skip the desktop prompt. Client labels, catalog entries, projects, layouts and nested actions cannot grant this permission.
- A separately started GUI or the CLI can prompt locally for access to the default folders for this session. Each factory scan from either requires fresh confirmation. A search from the verified desktop leaves this permission unchanged.
- MCP and ordinary remote clients can list results and refresh folders authorized at launch or through the session prompt. They receive `denied` for other searches and all factory scans. The Node client reads results with `listPlugins()`. Scripts with `plugins.read` receive an immutable `ctx.plugins` snapshot.

While a job runs, replies have `busy: true` and an empty `modules` array. A second job returns `busy`. Unsupported platforms return `unsupported` and unknown or stale scan arguments on an authorized request return `invalid`.

Each entry has `format` (`vst3` or `clap`), `path`, `id`, `fingerprint`, `source` (`file`, `module_info`, `factory` or `cache`), `classes` (`cid`, `plugin_id`, `name`, `vendor`, `role`), `duplicates` and `error`. An unavailable binary has a null fingerprint. A crash or a 10-second timeout affects only the scanned entry. Static discovery checks up to 100,000 paths, 8,192 modules and 16,384 class records. Each module allows up to 4,096 classes and 4 MiB of metadata.

The engine caches both formats’ factory results and failures beside the active settings file, for example in `settings.vst3-cache-v1` for `settings.json`. A refresh checks the path and binary fingerprint before reuse. Factories that mark their classes discardable are enumerated only on request and their results are never cached. To clear cached results, close the engine and remove its cache directory.
