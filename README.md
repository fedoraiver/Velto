# Velto

English | [中文](README.zh.md)

[Documentation](docs/README.md) · [Studio tour](docs/studio.md) · [User guide](docs/guide.md) · [Automation](docs/automation.md) · [Module map](docs/codebase/STRUCTURE.md)

Velto is a digital audio workstation prototype written in Rust. Edit the arrangement in a text editor or in a customizable egui workspace with dockable and detachable panels. In an ordinary session the desktop, CLI, and AI assistants using MCP share one [engine session](docs/codebase/ARCHITECTURE.md), including its selection, playhead, and undo history.

The UTF-8 `.velto` file holds the arrangement and references to resources. **When moving a project, keep the adjacent `.velto-resources` directory with it** for retained versions and offline plug-in state. Media references point to separate files, including recorded WAVs. Back up those originals separately. See [project storage and recovery](docs/codebase/INTEGRATIONS.md).

## Try Velto on Windows

Install a recent stable version of Rust and Cargo for the first build. Edits write directly to the open file. To try [Glass Tide](examples/Sketch.velto) with a temporary project copy and separate settings, open Windows PowerShell 5.1 or PowerShell 7 at the repository root.

```powershell
$demo = Join-Path $env:TEMP "Velto-$([guid]::NewGuid())"
New-Item -ItemType Directory -Path $demo | Out-Null
Copy-Item -LiteralPath .\examples\Sketch.velto -Destination $demo
.\tools\Start-Velto.ps1 -Project "$demo\Sketch.velto" -Settings "$demo\settings.json"
```

By default the launcher builds the workspace incrementally in `target/debug`, checks that the engine, GUI and CLI match, then publishes them to `target/use` and runs Velto from there. On later launches, add `-UseExisting` to the same command to verify and reuse that copy without Cargo or the VST3 SDK.

For multiple projects, add `-Managed` and use **Settings → Sessions** to share a project with other clients. Opening a `.veltopack` selects managed mode automatically. See [Collaboration](docs/collaboration.md) and [Project packages](docs/project-packages.md). Each managed participant starts with a private selection. The launcher returns after opening a managed session. Close it through **Sessions** or `close_session` after saving and disconnecting clients.

The title bar shows the Git commit and UTC build time. Open the temporary project in a text editor, change `tempo 108` to `tempo 120`, and save. The BPM at the top of the GUI updates automatically. Omitting `-Project` opens the original example.

The following fixed-port steps apply to ordinary sessions. Closing the window leaves the engine running. On Windows x64, reopen a matching session from a second terminal by repeating just the launcher command with the original paths in place of `$demo`. Press Ctrl+C in the original terminal to stop the engine.

For an incompatible session or another service on the default port `47351`, choose a free port. For example, add `-Port 47352` to the launcher command and put `--port 47352` before each CLI operation or the `mcp` subcommand.

In a second PowerShell terminal at the repository root, use the matching CLI to move the playhead to bar 2.

```powershell
'{"beat":4}' | .\target\use\velto.exe seek -
.\target\use\velto.exe status
```

The interface defaults to English. Choose **Settings → General → Language** to switch to Simplified Chinese. Without `-Settings`, Velto stores the preference in `%APPDATA%\Velto\settings.json` by default.

## What you can edit

Arrange notes in the piano roll or step sequencer, link [automation curves](docs/curve-links.md), [record MIDI](docs/midi-recording.md), and export [WAV or AIFF stems](docs/export-formats.md). On the desktop opened by the launcher, choose [MIDI ports](docs/midi-ports.md) or arm an [audio input for recording](docs/devices.md) in Settings. No startup flags are necessary.

You can trim and split media clips and edit fades, pitch, stretch and Warp anchors without changing the originals. These settings persist in the project. For basic playback or export, [prepare the source](docs/guide.md) from an approved directory. Preview skips unsupported processing and reports the affected clip. Export rejects affected jobs. Velto supports [VST2, VST3 and CLAP discovery](docs/plugin-discovery.md) on Windows x64 and [offline plug-in state](docs/plugin-history.md). The optional [VST3 host](docs/plugin-host.md) needs a matching bridge. The desktop started by the engine trusts local plug-ins by default. Other GUI or CLI launch requests still require local confirmation. Plugin compatibility depends on the device.

## Development and testing

```powershell
cargo build --workspace --locked
cargo test --workspace --locked
python .\tools\e2e.py --gui
```

The Python 3.10+ end-to-end harness uses a temporary project and simulated egui input to check GUI, CLI and MCP behavior. The command above includes offline WAV export. See [Testing](docs/codebase/TESTING.md) for the scope of `--no-audio`.

| Directory | Contents |
| --- | --- |
| [engine](engine/) | Project files, resources, commands, history, audio graph, devices and exports |
| [protocol](protocol/) | Shared data types, timing, routing, curves and WebSocket client |
| [ui](ui/) | Native eframe windows, egui editors and custom panels |
| [cli](cli/) | Command-line client, persistent sessions and MCP stdio bridge |
| [docs](docs/README.md) | Studio controls, project syntax, architecture, and module reference |
| [assets](assets/) | Icons, wordmarks, translations and factory key bindings |
| [tools](tools/) | Launcher, Python and JavaScript SDKs, and verification scripts |
| [examples](examples/) | Example projects |

See [Stack and startup](docs/codebase/STACK.md) for dependencies and the [development guidelines](AGENTS.md) for the bilingual documentation workflow. After installing the documentation dependencies, run `python .\tools\doc_sync.py` to check all pairs.
