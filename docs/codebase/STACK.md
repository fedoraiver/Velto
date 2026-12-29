# Stack and startup

English | [中文](STACK.zh.md)

[Documentation](../README.md) · [Module map](STRUCTURE.md)

## What Cargo builds

The [workspace](../../Cargo.toml) uses Rust 2024 and Cargo resolver 3. All four packages inherit version `0.1.0` and disable publishing. The edition specifies the language rules. The repository does not pin a compiler release. Use a recent stable toolchain and the dependency versions in [Cargo.lock](../../Cargo.lock).

| Package | Output | Direct dependencies and their jobs |
| --- | --- | --- |
| [velto-protocol](../../protocol/Cargo.toml) | Shared Rust library | `serde` and `serde_json` encode requests and snapshots. `schemars` describes inputs such as curves, devices and MIDI. `tungstenite` provides the synchronous WebSocket client. |
| [velto-engine](../../engine/Cargo.toml) | Project server | `tungstenite` accepts local connections. Serde decodes `Command` and `schemars` generates the catalog. `tempfile` stages writes, `sha2` checks scripts and resources, and `rand` supplies IDs. |
| [velto-ui](../../ui/Cargo.toml) | Desktop client | egui and eframe 0.36.2 draw the workspace through wgpu. The client uses Serde and the protocol library. Windows builds use `rfd` for dialogs and `raw-window-handle` with `windows-sys` for window icons. |
| [velto](../../cli/Cargo.toml) | CLI and MCP stdio bridge | Uses the protocol crate and `serde_json` for both modes. One executable handles both. |

The [UI build script](../../ui/build.rs) uses `image` to resize icons and `winresource` to embed Windows resources.

## Audio, MIDI and file formats

- [Audio graph](ARCHITECTURE.md) and [devices](../devices.md) use `cpal` 0.18.2 for input and output, `ringbuf` for bounded queues and `triple_buffer` for playback plans and reports. The engine has its own [WAV and AIFF writer](../../engine/src/audio/export_format.rs).
- `midly` handles [MIDI files](../../engine/src/midi.rs). `midir` connects [approved ports](../midi-ports.md) with the WinRT backend on Windows. [SVG curve import](../../engine/src/session/curve_io/svg.rs) uses `roxmltree` and `svgtypes`.
- On Windows x64 the engine uses `windows-sys` for [VST2, VST3 and CLAP discovery](../plugin-discovery.md). The isolated [worker](../plugin-host.md) handles VST2 and CLAP in Rust. VST3 requires a C++ SDK bridge.

## From the launcher to the first frame

Run these commands at the repository root in PowerShell on Windows. The launcher expects `.exe` files. The last line opens the bundled example for editing. Use `-Project` with a copy to keep the original intact.

```powershell
cargo build --workspace --locked
.\tools\Start-Velto.ps1
```

1. [Start-Velto.ps1](../../tools/Start-Velto.ps1) looks for three programs in `target/debug`. If any is missing, it builds the workspace. Build explicitly after source changes because the script checks for file existence.
2. The [engine](../../engine/src/main.rs) requires an existing `.velto` file and a settings path ending in `.json`. It binds a loopback port and opens a session. The launcher starts the GUI only after a successful CLI `status` probe while the engine is still running. The probe can succeed with invalid project text or settings. Check `result.document.error` and `result.settings_error` in `get`.
3. The [GUI](../../ui/src/main.rs) starts its network worker and draws the main window. Detached panels use native viewports in the same process. Editing works without an audio device. Playback, live notes routed to internal tracks and monitoring request the configured output on demand.

## Configuration and development tools

The launcher accepts `-Project`, `-Port`, and `-Settings`. Use `-Actions` for a trusted manifest. The desktop provides device controls by default. To share access with other clients, use `-MidiPorts` for specific ports, `-AllowAudioInput` for input monitoring or `-AllowAudioRecording` for input and recording. Use `-MediaDir` for media access and `-Vst2Dir`, `-Vst3Dir` or `-ClapDir` for search folders. Each grant has a separate scope. Relative arguments resolve from the caller's directory. The launcher locates the bundled example and binaries from its own path. Closing the GUI leaves the engine running. Ctrl+C in the launch terminal ends the launcher and stops its engine. See [client connections](INTEGRATIONS.md) for settings paths and timeouts. The terminal controls apply to ordinary launches. `-Managed` and `.veltopack` accept `-MediaDir` and `-Settings` but reject `-Port`, `-Actions`, device sharing flags and plug-in search directories.

[Python actions](../automation.md) run in separate Python 3.10+ processes. The [JavaScript SDK](../javascript.md) uses the built-in WebSocket in Node.js 22.13+ and includes TypeScript declarations. Both runtimes are optional for the desktop.

Cargo runs rustfmt and Rust tests. The end-to-end harness uses the Python 3.10+ standard library. Documentation checks require [markdown-it-py](../../tools/requirements-docs.txt). See [Testing](TESTING.md) for commands.

The optional [documentation review tool](../../.agents/skills/review-docs/references/tooling.md) uses Git, PowerShell 7, Node.js 22.13 or later, and npm. It keeps dependencies and review sessions under `tmp/review-docs/` in each worktree.

## Check the build yourself

- [Workspace profiles](../../Cargo.toml) disable debug information in development builds and set the engine's development optimization level to 1.
- [The documentation workflow](../../.github/workflows/docs.yml) uses Python 3.12 on Ubuntu. To see the resolved versions of direct Rust dependencies, run `cargo tree --workspace --depth 1 --locked`.
