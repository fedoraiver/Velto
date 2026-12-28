# Module map

English | [中文](STRUCTURE.zh.md)

[Documentation](../README.md) · [Architecture](ARCHITECTURE.md) · [Studio tour](../studio.md)

Start with the feature you care about. Each row links to the file that implements it and names a symbol you can search for. The [workspace manifest](../../Cargo.toml) groups code by program and shared library. Rust modules live in each package's `src/` directory.

## Entry points and shared data

| Where to start | Symbol | Responsibility |
| --- | --- | --- |
| [engine/src/main.rs](../../engine/src/main.rs) | `run`, `client` | Opens one project, accepts local WebSocket connections, decodes requests, and queues calls for the session. |
| [ui/src/main.rs](../../ui/src/main.rs) | `main`, `Application::ui`, `Studio::receive` | Starts eframe, applies snapshots and command replies, lays out panels, and forwards control actions when online. |
| [cli/src/main.rs](../../cli/src/main.rs) | `run`, `forward` | Reads arguments or UTF-8 stdin. A normal invocation sends one request. The `mcp` subcommand starts the bridge. |
| [cli/src/mcp.rs](../../cli/src/mcp.rs) | `serve`, `reply` | Handles JSON-RPC over stdio. Translates tool discovery and calls into engine requests and wraps replies. |
| [protocol/src/lib.rs](../../protocol/src/lib.rs) | `command`, `Client`, `Document`, `Status` | Defines the shared wire types, beat calculations, audibility rules, and synchronous WebSocket client. This library has no process of its own. |

## Inside the engine

| Feature | File and symbols | Input and result |
| --- | --- | --- |
| Operation catalog | [api.rs](../../engine/src/api.rs) · `Command`, `describe` | The tagged enum defines operation names, typed arguments, and English descriptions. Schema generation produces the tool list for the GUI and MCP. |
| Session and history | [session.rs](../../engine/src/session.rs) · `Session::execute`, `save`, `poll`, `external`, `install` | Executes commands, checks revisions, saves edits, and manages undo and redo. Rechecks watcher results and clears history on accepted external changes. Installs valid arrangements and updates selection and playback. |
| Automation | [Actions and events](../../engine/src/automation/mod.rs), [transactions](../../engine/src/transaction.rs), [workers](../../engine/src/scripts.rs) | Check permissions and context, launch script jobs and commit a batch against its original revision. |
| Project grammar | [format.rs](../../engine/src/format.rs) · `Reader`, `parse`, `read` | Converts UTF-8 text to a `Project` or a line-specific diagnostic. Resolves pattern references and expands repeats and transpositions. |
| Editing | [edit.rs](../../engine/src/edit.rs) · `track`, `clip`, `note` | Constructs candidate text and selection for a single undoable change. |
| File monitoring | [reload.rs](../../engine/src/reload.rs) · `Watcher`, `read_text` | Reads bounded UTF-8 files, filters transient changes, and supplies the latest stable text or read error to `Session` and `SettingsStore` through separate watchers. |
| Playback and export | [audio.rs](../../engine/src/audio.rs), [graph.rs](../../engine/src/audio/graph.rs), [wav.rs](../../engine/src/audio/wav.rs), [export_format.rs](../../engine/src/audio/export_format.rs) | Compiles the routing graph and mixes audio blocks for the device and the WAV and AIFF writers. |
| Local preferences | [settings.rs](../../engine/src/settings.rs) · `SettingsStore` | Loads, watches, and saves the UI language and desktop preferences separately from the project. Reports the active path and configuration errors. |
| Files | [files.rs](../../engine/src/files.rs), [midi.rs](../../engine/src/midi.rs) | Handles project switching, copies and MIDI file exchange. |

## Inside the studio window

| Area | File and symbols | What stays in the window |
| --- | --- | --- |
| Workspace | [main.rs](../../ui/src/main.rs), [layout.rs](../../ui/src/layout.rs), [workbench.rs](../../ui/src/workbench.rs) | Draws docked and detached panels and routes shortcuts and menu actions. |
| Preferences | [preferences.rs](../../ui/src/preferences.rs), [theme.rs](../../ui/src/theme.rs), [actions.rs](../../ui/src/actions.rs) | Configures colors, metrics, key bindings, toolbar and gestures. |
| Arrangement and piano roll | [arrangement.rs](../../ui/src/arrangement.rs), [piano.rs](../../ui/src/arrangement/piano.rs) | Maps beats and pitches to screen positions. Previews drag gestures and commits each edit on release. |
| Inspection, mixing and sequencing | [panels.rs](../../ui/src/panels.rs), [widgets.rs](../../ui/src/widgets.rs), [steps.rs](../../ui/src/steps.rs) | Displays project properties, editable channel strips and a step grid. |
| Source and Actions | [editor.rs](../../ui/src/editor.rs) · `Draft`, `Palette`, `template` | Holds unsaved text and its base revision. Builds editable JSON arguments from the catalog and displays replies. |
| Network worker | [remote.rs](../../ui/src/remote.rs) · `Remote`, `connected`, `Event` | Runs blocking network calls away from rendering. Sends commands, polls snapshots, updates the catalog, and reconnects. |
| Live GUI test | [live_tests.rs](../../ui/src/live_tests.rs) · `live_gui_parity` | Test-only code clicks actual egui controls in memory and checks the results against a separate engine. |

## Supporting files and entry points

- [Start-Velto.ps1](../../tools/Start-Velto.ps1) starts the Windows session. [Sketch.velto](../../examples/Sketch.velto) is the editable example. [assets](../../assets/) holds design images and translations.
- [e2e.py](../../tools/e2e.py) starts isolated programs for [cross-client tests](TESTING.md). The launcher and these tests both look under `target/debug`.
- [doc_sync.py](../../tools/doc_sync.py) checks the Markdown pairs, [test_doc_sync.py](../../tools/test_doc_sync.py) tests the checker, and the [GitHub workflow](../../.github/workflows/docs.yml) runs both. See the [development guidelines](../../AGENTS.md) for document naming and placement.
- [review-docs](../../.agents/skills/review-docs/SKILL.md) coordinates factual review, translation, and independent review. Its [PowerShell launcher](../../.agents/skills/review-docs/scripts/check-docs.ps1) runs the local link checker and records review evidence.
