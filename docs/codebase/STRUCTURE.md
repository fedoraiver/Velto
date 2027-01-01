# Module map

English | [中文](STRUCTURE.zh.md)

[Documentation](../README.md) · [Architecture](ARCHITECTURE.md) · [Studio tour](../studio.md)

Find a feature below and follow its links from the public request to its implementation. The [workspace manifest](../../Cargo.toml) lists four programs and two shared Rust libraries.

## Entry points and shared data

| Where to start | Symbol | Responsibility |
| --- | --- | --- |
| [engine/src/main.rs](../../engine/src/main.rs) | `run`, `client` | Opens one `.veltopack`, accepts local WebSocket connections, decodes requests, and queues calls for the session. |
| [manager/src/main.rs](../../manager/src/main.rs) · [request client](../../protocol/src/manager.rs) | `--build-info`, `--request`, `--serve` | Reports build information, forwards a single request or runs the local session manager. |
| [local/src/lib.rs](../../local/src/lib.rs) | [project locks](../../local/src/project_lock.rs), [user data](../../local/src/user_data.rs) | Provides local utilities shared by the Manager and engine. |
| [Manager](../../manager/src/manager.rs) · [engine launch](../../manager/src/manager/engine.rs) | `open_session`, `list_sessions`, `show_session`, `close_session` | Routes requests by package and session, checks reuse, and starts an engine for exclusive creation. |
| [ui/src/main.rs](../../ui/src/main.rs) | `main`, `Application::ui`, `Studio::receive` | Starts eframe, applies snapshots and command replies, lays out panels, and forwards control actions when online. |
| [cli/src/main.rs](../../cli/src/main.rs) | `run`, `forward` | Reads arguments or UTF-8 stdin. Use `session` for a persistent socket or `mcp` for the bridge. |
| [cli/src/mcp.rs](../../cli/src/mcp.rs) | `serve`, `reply` | Handles JSON-RPC over stdio. Translates tool discovery and calls into engine requests and wraps replies. |
| [protocol/src/lib.rs](../../protocol/src/lib.rs) | `command`, `Client`, `Document`, `Status` | Defines the shared wire types, beat calculations, audibility rules, and synchronous WebSocket client. This library has no process of its own. |
| [parameters.rs](../../protocol/src/parameters.rs), [curves.rs](../../protocol/src/curves.rs), [links.rs](../../protocol/src/curves/links.rs) | `Parameter`, `CurveInstance`, `prepare_lanes` | Define addresses and ranges, follow note IDs and resolve linked axes and transforms for each target. |
| [time_map.rs](../../protocol/src/time_map.rs), [routing.rs](../../protocol/src/routing.rs) | `Project::seconds_at`, `Project::routing` | Map project beats to time and order channels by signal dependencies. |

## Inside the engine

| Feature | File and symbols | Input and result |
| --- | --- | --- |
| Operation catalog | [api.rs](../../engine/src/api.rs) · `Command`, `describe` | The tagged enum defines operation names, typed arguments, and English descriptions. Schema generation produces the tool list for the GUI and MCP. |
| Session and history | [session.rs](../../engine/src/session.rs) · `dispatch_from`, `execute_from`, `save`, `poll`, `install` | Serialize commands, verify revisions and file contents, manage undo and redo, accept external changes and refresh playback. |
| Automation | [Actions and events](../../engine/src/automation/mod.rs), [transactions](../../engine/src/transaction.rs), [workers](../../engine/src/scripts.rs) | Check permissions and context, launch script jobs and commit a batch against its original revision. |
| Project grammar | [format.rs](../../engine/src/format.rs) · `Reader`, `parse`, `read` | Converts UTF-8 text to a `Project` or a line-specific diagnostic. Resolves pattern references and expands repeats and transpositions. |
| Editing | [edit.rs](../../engine/src/edit.rs), [clips.rs](../../engine/src/edit/clips.rs), [notes.rs](../../engine/src/edit/notes.rs) | Construct candidate text and selection for track, placement and note edits. |
| Media | [media.rs](../../engine/src/edit/media.rs), [regions.rs](../../engine/src/edit/regions.rs), [warp.rs](../../engine/src/edit/regions/warp.rs) | Change source references, clip bounds, fades and time mapping without writing the original file. |
| Curves | [curves.rs](../../engine/src/session/curves.rs), [curve_io.rs](../../engine/src/session/curve_io.rs), [quantize.rs](../../protocol/src/quantize.rs) | Edit and sample curves, preview imports and quantization, and export shapes. |
| File monitoring | [reload.rs](../../engine/src/reload.rs) · `Watcher`, `read_text` | Reads bounded UTF-8 files, filters transient changes, and supplies the latest stable text or read error to `Session` and `SettingsStore` through separate watchers. |
| Audio graph | [audio.rs](../../engine/src/audio.rs), [graph.rs](../../engine/src/audio/graph.rs), [controls](../../engine/src/audio/controls/mod.rs) | Prepare routing and control data, exchange plans and reports, and process bounded blocks. |
| Devices and takes | [devices.rs](../../engine/src/session/devices.rs), [capture.rs](../../engine/src/audio/capture.rs), [audio_recording.rs](../../engine/src/session/audio_recording.rs) | Check input access and ownership, queue captured frames and commit a WAV reference and placement. |
| MIDI | [ports](../../engine/src/session/midi_ports/mod.rs), [live input](../../engine/src/session/midi_input.rs), [recording](../../engine/src/session/recording.rs), [files](../../engine/src/midi.rs) | Route approved ports and live triggers, record notes and controls, and exchange MIDI files. |
| Mix and stems | [exports.rs](../../engine/src/exports.rs), [wav.rs](../../engine/src/audio/wav.rs), [codecs.rs](../../engine/src/audio/codecs.rs), [export_format.rs](../../engine/src/audio/export_format.rs) | Queue project snapshots and encode stereo files on a worker thread. |
| Local preferences | [settings.rs](../../engine/src/settings.rs) · `SettingsStore` | Loads, watches, and saves language, desktop, device and backup preferences separately from the project. Reports the active path and configuration errors. |
| Project packages | [package_workspace.rs](../../engine/src/package_workspace.rs), [managed.rs](../../engine/src/session/managed.rs), [pack.rs](../../engine/src/session/pack.rs) | Verify the package and private workspace, save back with `save_package` or write a separate package with `pack_project`. |
| Archives and recovery | [collect.rs](../../engine/src/session/collect.rs), [templates.rs](../../engine/src/templates.rs), [backups.rs](../../engine/src/session/backups.rs) | Export an archive directory or create a new package from a template or verified backup. |
| Resource Manager | [resource_pool.rs](../../engine/src/resource_pool.rs), [resources.rs](../../engine/src/session/resources.rs), [purge.rs](../../engine/src/session/resources/purge.rs) | Retain versions, list users, reuse or protect resources, and validate a purge preview. |
| Plug-ins | [discovery.rs](../../engine/src/plugins/discovery.rs), [windows.rs](../../engine/src/plugins/windows.rs), [CLAP host](../../engine/src/plugins/host/clap/mod.rs), [plugin_history.rs](../../engine/src/session/plugin_history.rs) | Separate discovery and offline history from the [worker](../../engine/src/plugins/host/mod.rs) and [editor approval](../../engine/src/session/plugin_editor.rs). |

## Inside the studio window

| Area | File and symbols | What stays in the window |
| --- | --- | --- |
| Workspace | [main.rs](../../ui/src/main.rs), [layout.rs](../../ui/src/layout.rs), [workbench.rs](../../ui/src/workbench.rs) | Draws docked and detached panels and routes shortcuts and menu actions. |
| Preferences | [preferences.rs](../../ui/src/preferences.rs), [theme.rs](../../ui/src/theme.rs), [actions.rs](../../ui/src/actions.rs) | Configures colors, metrics, key bindings, toolbar and gestures. |
| Custom panels | [editor](../../ui/src/custom_panels/editor.rs), [renderer](../../ui/src/custom_panels/render.rs), [music controls](../../ui/src/music_controls/mod.rs) | Bind actions, knobs, faders and meters to the same commands and snapshots as the mixer. |
| Input | [keyboard](../../ui/src/keyboard/mod.rs), [MIDI Learn](../../ui/src/midi_learn/mod.rs), [devices](../../ui/src/devices.rs) | Edit layers, mappings and device preferences. The engine controls access. |
| Arrangement and piano roll | [arrangement.rs](../../ui/src/arrangement.rs), [piano.rs](../../ui/src/arrangement/piano.rs) | Maps beats and pitches to screen positions. Previews drag gestures and commits each edit on release. |
| Curves, media and resources | [curves](../../ui/src/curves/mod.rs), [media](../../ui/src/media.rs), [resources](../../ui/src/resources.rs) | Edit curves, preview placement changes and inspect retained versions. |
| Inspection, mixing and sequencing | [panels.rs](../../ui/src/panels.rs), [widgets.rs](../../ui/src/widgets.rs), [steps.rs](../../ui/src/steps.rs) | Displays project properties, editable channel strips and a step grid. |
| Source and Actions | [editor.rs](../../ui/src/editor.rs) · `Draft`, `Palette`, `template` | Holds unsaved text and its base revision. Builds editable JSON arguments from the catalog and displays replies. |
| Network worker | [remote.rs](../../ui/src/remote.rs) · `Remote`, `connected`, `Event` | Runs blocking network calls away from rendering. Sends commands, polls snapshots, updates the catalog, and reconnects. |
| Live GUI test | [live_tests.rs](../../ui/src/live_tests.rs) · `live_gui_parity` | Test-only code clicks actual egui controls in memory and checks the results against a separate engine. |

## Supporting files and entry points

- [Start-Velto.ps1](../../tools/Start-Velto.ps1) starts the Windows session. It creates `%LOCALAPPDATA%\Velto\Projects\Sketch.veltopack` from the [factory package](../../assets/templates/Sketch.veltopack) only when missing. [assets](../../assets/) also holds factory bindings, design images and translations.
- [velto_sdk](../../tools/velto_sdk/__init__.py) and its [worker](../../tools/velto_sdk/worker.py) support trusted Python actions. [The Node.js Manager client](../../tools/velto-js/manager.mjs) opens and lists sessions. [velto-js](../../tools/velto-js/index.mjs) connects Node.js clients to the engine.
- [e2e.py](../../tools/e2e.py) runs [cross-client tests](TESTING.md) with isolated processes from Cargo’s debug output (normally `target/debug`). The [launcher](STACK.md) uses the deployment in `target/use`.
- [doc_sync.py](../../tools/doc_sync.py) checks the Markdown pairs, [test_doc_sync.py](../../tools/test_doc_sync.py) tests the checker, and the [GitHub workflow](../../.github/workflows/docs.yml) runs both. See the [development guidelines](../../AGENTS.md) for document naming and placement.
- [review-docs](../../.agents/skills/review-docs/SKILL.md) coordinates factual review, translation, and independent review. Its [PowerShell launcher](../../.agents/skills/review-docs/scripts/check-docs.ps1) runs the local link checker and records review evidence.
