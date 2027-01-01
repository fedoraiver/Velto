# Stack and startup

English | [中文](STACK.zh.md)

[Documentation](../README.md) · [Module map](STRUCTURE.md)

## What Cargo builds

The [workspace](../../Cargo.toml) uses Rust 2024 and Cargo resolver 3. All packages inherit version `0.1.0` and disable publishing. The edition specifies the language rules. The repository does not pin a compiler release. Use a recent stable toolchain and the dependency versions in [Cargo.lock](../../Cargo.lock).

| Package | Output | Dependencies and responsibilities |
| --- | --- | --- |
| [velto-protocol](../../protocol/Cargo.toml) | Shared Rust library | `serde` and `serde_json` encode requests and snapshots. `schemars` describes inputs such as curves, devices and MIDI. The synchronous WebSocket client uses `tungstenite`. |
| [velto-manager](../../manager/Cargo.toml) | `velto-manager.exe` manages local sessions | Accepts requests from the [Manager client](../../protocol/src/manager.rs), looks up sessions by package and starts or reuses a matching engine. |
| [velto-engine](../../engine/Cargo.toml) | `velto-engine.exe` runs one project session | `tungstenite` accepts local connections. Serde decodes `Command` and `schemars` generates the catalog. `tempfile` stages writes, `sha2` checks scripts and resources, and `rand` supplies IDs. |
| [velto-ui](../../ui/Cargo.toml) | `velto-gui.exe` desktop client | egui and eframe 0.36.2 draw the workspace through wgpu. The client uses Serde and the protocol library. Windows builds use `rfd` for dialogs and `raw-window-handle` with `windows-sys` for window icons. |
| [velto](../../cli/Cargo.toml) | `velto-cli.exe` CLI and MCP stdio bridge | Uses the protocol crate and `serde_json` for both modes. One executable handles both. |

The [UI build script](../../ui/build.rs) uses `image` to resize icons and `winresource` to embed Windows resources.

## Audio, MIDI and file formats

- [Audio graph](ARCHITECTURE.md) and [devices](../devices.md) use `cpal` 0.18.2 for input and output, `ringbuf` for bounded queues and `triple_buffer` for playback plans and reports. The engine has its own [WAV and AIFF writer](../../engine/src/audio/export_format.rs). The [compressed export encoders](../../engine/src/audio/codecs.rs) use `rusty_mp3`, `flacenc`, `vorbis_rs` and `veloce-aac`.
- `midly` handles [MIDI files](../../engine/src/midi.rs). `midir` connects [approved ports](../midi-ports.md) with the WinRT backend on Windows. [SVG curve import](../../engine/src/session/curve_io/svg.rs) uses `roxmltree` and `svgtypes`.
- On Windows x64 the engine uses `windows-sys` for [VST2, VST3 and CLAP discovery](../plugin-discovery.md). The isolated [worker](../plugin-host.md) handles VST2 and CLAP in Rust. VST3 requires a C++ SDK bridge.

## From the launcher to the first frame

Run the launcher from the repository root in PowerShell on Windows. It opens the editable Sketch package by default.

```powershell
.\tools\Start-Velto.ps1
```

1. [Start-Velto.ps1](../../tools/Start-Velto.ps1) uses [Velto-Build.ps1](../../tools/Velto-Build.ps1) to build the locked workspace, locate the four executables from Cargo's output and deploy them together under `target/use`. `-UseExisting` skips the build and requires a verified deployment. Omit it after source changes.
2. With no `-Project`, the launcher copies the [factory package](../../assets/templates/Sketch.veltopack) to `%LOCALAPPDATA%\Velto\Projects\Sketch.veltopack` if missing. It never replaces an existing copy. Use `-Project` to open another `.veltopack` or add `-Create` with an unused package path to create one.
3. By default the [Manager](../../manager/src/manager.rs) handles `open_session` with `desktop: true`. It starts or reuses an engine for the package and returns the session ID and port. For creation it passes `--create` to the [engine](../../manager/src/manager/engine.rs). Only explicit headless creation with `claim_owner: true` also passes `--claim-owner`.
4. The [GUI](../../ui/src/main.rs) starts its network worker and draws the main window. Detached panels use native viewports in the same process. Editing works without an audio device. Playback, live notes routed to internal tracks and monitoring request the configured output on demand.

Double-clicking the deployed `velto-gui.exe` opens the start page without a console. Once you choose a project, the desktop runs `velto-manager.exe --build-info` from the same directory and checks the build ID. If it matches, the desktop runs `velto-manager.exe --request`. On Windows the desktop uses `CREATE_NO_WINDOW` for both calls.

The `--request` process reads one JSON request line from stdin, starts `velto-manager.exe --serve` if needed and writes one JSON reply line to stdout. With `--port` the GUI connects directly to an existing engine.

## Configuration and development tools

Relative arguments resolve from the caller's directory. The launcher finds its own binaries and examples relative to the script. Both launch modes accept `-Settings` and `-MediaDir` for settings and approved external media folders. Generated media owned by the package needs no directory grant.

An explicit `-Port` starts a direct session for an existing `.veltopack`. Direct options also include `-Actions` for a trusted manifest, `-MidiPorts`, `-AllowAudioInput` and `-AllowAudioRecording` for device sharing, and `-Vst2Dir`, `-Vst3Dir` and `-ClapDir` for plug-in search. Each grant has a separate scope. These options cannot be combined with `-Managed` or `-Create`. In direct mode Ctrl+C in the launch terminal stops the engine. See [client connections](INTEGRATIONS.md) for settings paths and timeouts.

[Python actions](../automation.md) run in separate Python 3.10+ processes. The [JavaScript SDK](../javascript.md) uses the built-in WebSocket in Node.js 22.13+ and includes TypeScript declarations. Its [Manager client](../../tools/velto-js/manager.mjs) requires an absolute path to the chosen `velto-manager.exe`. Both runtimes are optional for the desktop.

Cargo runs rustfmt and Rust tests. The end-to-end tests use the Python standard library and require Python 3.10 or later. Documentation checks require [markdown-it-py](../../tools/requirements-docs.txt). See [Testing](TESTING.md) for commands.

The optional [documentation review tool](../../.agents/skills/review-docs/references/tooling.md) uses Git, PowerShell 7, Node.js 22.13 or later, and npm. It keeps dependencies and review sessions under `tmp/review-docs/` in each worktree.

## Check the build yourself

- [Workspace profiles](../../Cargo.toml) disable debug information in development builds and set the engine's development optimization level to 1.
- [The documentation workflow](../../.github/workflows/docs.yml) uses Python 3.12 on Ubuntu. To see the resolved versions of direct Rust dependencies, run `cargo tree --workspace --depth 1 --locked`.
