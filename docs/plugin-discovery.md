# Discover VST3 and CLAP plug-ins on Windows x64

English | [中文](plugin-discovery.zh.md)

## Find a processor

1. Open **Settings → Plug-ins** and select **Discover plug-ins**. The engine asks before it reads the default folders for the first time in a session. Connected clients can read the results, including local paths. Opening a project or the manager starts no search.
2. Search by name, vendor, path or class ID. Expand a module to see the path, SHA-256 fingerprint and processor class IDs. **Refresh list** reads the current results without touching plug-in files.
3. If the file has no metadata or you want to verify the list, choose **Scan…** for that module. Check the full path and fingerprint in the Windows dialog. Approve only code you trust. Select **Problems** to see failed entries. Use **Rescan…** to retry a failed factory scan or **Discover plug-ins** after replacing or removing files.

**A scan runs native code with your account privileges.** A separate process limits the impact of crashes and timeouts. It cannot prevent access to files or the network. The engine requires a new confirmation for each factory scan. It never creates processor instances or starts audio during discovery.

## Files and identity

By default Velto checks the [Windows user and system locations](https://steinbergmedia.github.io/vst3_dev_portal/pages/Technical+Documentation/Locations+Format/Plugin+Locations.html) in that order, normally `%LOCALAPPDATA%\Programs\Common\VST3` and `%CommonProgramFiles%\VST3`. To limit a session to specific folders, append `--vst3-dir "D:\My VST3"` to the [engine command](guide.md). Repeat the option for additional folders. These options replace the defaults and authorize static discovery there for the session. Relative paths start in the launch directory.

For [CLAP](https://github.com/free-audio/clap/blob/main/include/clap/entry.h), the defaults also include the sibling `CLAP` directories and the semicolon-separated folders in `CLAP_PATH`. With any explicit folder option, only the specified pairs of format and folder are searched. Use `--clap-dir "D:\My CLAP"` for CLAP. Repeat both options for a shared directory. Discovery checks standalone `.clap` files. Approve a [factory scan](https://github.com/free-audio/clap/blob/main/include/clap/factory/plugin-factory.h) to enumerate descriptors without creating instances.

The engine walks subfolders, skips reparse points and treats each `.vst3` directory as one package. It checks the x64 DLL header of a standalone file or `Name.vst3\Contents\x86_64-win\Name.vst3`. For packages it reads [moduleinfo.json](https://steinbergmedia.github.io/vst3_dev_portal/pages/Technical+Documentation/VST+Module+Architecture/ModuleInfo-JSON.html) from `Contents\Resources`, falling back to `Contents` when absent. Missing metadata leaves a file available for scanning. Invalid metadata produces an entry diagnostic.

A module's `id` identifies its canonical path. Its `fingerprint` identifies the binary contents. A module can supply several processors. For VST3, each processor's `cid` is a 32-digit uppercase hexadecimal [Windows VST3 UID](https://github.com/steinbergmedia/vst3_public_sdk/blob/master/source/vst/utility/uid.h). Only `Audio Module Class` entries appear. For CLAP 1.x, `cid` is the exact case-sensitive [descriptor ID](https://github.com/free-audio/clap/blob/main/include/clap/plugin.h). Velto accepts nonblank IDs of up to 256 UTF-8 bytes without control characters. For duplicate IDs within a format, fresh factory results take precedence over cached results, then metadata. Ties follow folder order and sorted directory traversal. Other copies remain visible under `duplicates`.

Discovery reports processor types only. A class ID does not identify a project instance or a state version. The presence of an editor or controller says nothing about window automation or runtime compatibility.

## Public operations

The GUI, [CLI and MCP](guide.md) share the operations in `describe`. Check `list_capabilities.plugin_discovery` for platform support. These operations leave the project revision and undo history unchanged.

| Operation | Arguments | Result |
| --- | --- | --- |
| `discover_plugins` | None | Start a static refresh. The engine reads files and reuses matching cache entries without loading modules. |
| `scan_plugin` | `id`, `fingerprint` from the same entry | Request local confirmation for one new [factory enumeration](https://github.com/steinbergmedia/vst3_pluginterfaces/blob/master/base/ipluginbase.h). The engine and child recheck the binary before loading. |
| `list_plugins` | None | Poll until `busy` is false. Check `discovered`, the job-level `error` and each entry in `modules`. |

While a job runs, replies have `busy: true` and an empty `modules` array. A second job returns `busy`. Unsupported platforms return `unsupported` and unknown or stale scan arguments return `invalid`. Local GUI and CLI requests can open the engine's confirmation dialog. MCP can read the list and refresh already authorized folders. Requests that would require approval through MCP return `denied`. The Node client reads the current list with `listPlugins()`. Scripts with the explicit `plugins.read` permission receive an immutable `ctx.plugins` snapshot. Projects, layouts, actions and cache files cannot grant execution permission.

Each entry has `format` (`vst3` or `clap`), `path`, `id`, `fingerprint`, `source` (`file`, `module_info`, `factory` or `cache`), `classes` (`cid`, `plugin_id`, `name`, `vendor`), `duplicates` and `error`. An unavailable binary has a null fingerprint. A crash or a 10-second timeout affects only the scanned entry. Static discovery checks up to 100,000 paths, 8,192 modules and 16,384 class records. Each module allows up to 4,096 classes and 4 MiB of metadata.

The engine caches both formats’ factory results and failures beside the active settings file, for example in `settings.vst3-cache-v1` for `settings.json`. A refresh checks the path and binary fingerprint before reuse. Factories that mark their classes discardable are enumerated only on request and their results are never cached. To clear cached results, close the engine and remove its cache directory.
