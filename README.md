# Velto

English | [中文](README.zh.md)

[Documentation](docs/README.md) · [Studio tour](docs/studio.md) · [User guide](docs/guide.md) · [Automation](docs/automation.md) · [Module map](docs/codebase/STRUCTURE.md)

Velto is a digital audio workstation prototype written in Rust. One UTF-8 text file holds your entire project. Edit notes and arrangements in a text editor, or let an AI assistant work on the project through MCP. The GUI, CLI, and MCP connect to one engine and share the selection, playhead, and undo history.

## Try Velto on Windows

Install a recent stable version of Rust and Cargo. Edits write directly to the open file. To try [Glass Tide](examples/Sketch.velto) with a temporary project copy and separate settings, open PowerShell at the repository root and run these commands.

```powershell
$demo = Join-Path $env:TEMP "Velto-$([guid]::NewGuid())"
Copy-Item -LiteralPath .\examples\Sketch.velto -Destination "$demo.velto"
.\tools\Start-Velto.ps1 -Project "$demo.velto" -Settings "$demo.json"
```

The launcher builds missing executables, starts the engine and GUI, and prints the open project's path. Open that copy in a text editor, change `tempo 108` to `tempo 120`, and save. The BPM at the top of the GUI updates automatically. Omitting `-Project` opens the original example.

If the default port `47351` is busy, choose a free port. For example, add `-Port 47352` to the launcher command and put `--port 47352` before each CLI operation or the `mcp` subcommand. The engine keeps running after the window closes. Press Ctrl+C in the launch terminal to stop it.

In a second terminal, switch to the repository root and move the playhead to bar 2 from the command line.

```powershell
'{"beat":4}' | .\target\debug\velto.exe seek -
.\target\debug\velto.exe status
```

The interface defaults to English. Choose **Settings → Language** to switch to Simplified Chinese. Without `-Settings`, Velto stores the preference in `%APPDATA%\Velto\settings.json` by default.

## Development and testing

```powershell
cargo build --workspace --locked
cargo test --workspace --locked
python .\tools\e2e.py --gui
```

The end-to-end test requires Python 3.10 or later. It checks that GUI, CLI, and MCP operations and state stay in sync on a temporary project. It clicks controls in memory and runs without an audio device.

| Directory | Contents |
| --- | --- |
| [engine](engine/) | Project parsing, hot reload, command handling, and synthesizer preview |
| [protocol](protocol/) | Shared data types and WebSocket client |
| [ui](ui/) | Dockable egui panels and native eframe windows |
| [cli](cli/) | Command-line client and MCP stdio server |
| [docs](docs/README.md) | Studio controls, project syntax, architecture, and module reference |
| [assets](assets/) | Icons, wordmarks, and design assets |
| [tools](tools/) | Launcher and verification scripts |
| [examples](examples/) | Example projects |

Edit notes in the piano roll or step sequencer, route tracks through the mixer, and export [WAV or AIFF stems](docs/export-formats.md). Velto imports and exports MIDI files and connects to [approved MIDI ports](docs/midi-ports.md). You can [record an armed input](docs/devices.md) to a new WAV and [discover VST3 plug-ins](docs/plugin-discovery.md). Playback of media clips and third-party plug-ins is unavailable. See the [development guidelines](AGENTS.md) for the bilingual documentation workflow. After installing the documentation dependencies, run `python .\tools\doc_sync.py` to check all pairs.
