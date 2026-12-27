# Stack and startup

English | [中文](STACK.zh.md)

[Documentation](../README.md) · [Module map](STRUCTURE.md)

## What Cargo builds

The [workspace](../../Cargo.toml) uses Rust 2024 and Cargo resolver 3. All four packages inherit version `0.1.0` and disable publishing. The edition specifies the language rules. The repository does not pin a compiler release. Use a recent stable toolchain and the dependency versions in [Cargo.lock](../../Cargo.lock).

| Package | Output | Direct dependencies and their jobs |
| --- | --- | --- |
| [velto-protocol](../../protocol/Cargo.toml) | Shared library crate | `serde` and `serde_json` encode data and commands. `schemars` describes live MIDI input for the engine catalog. `tungstenite` carries text messages over WebSocket. |
| [velto-engine](../../engine/Cargo.toml) | Project server | Uses the protocol crate, Serde, JSON, and `tungstenite`. `schemars` generates command schemas, `tempfile` stages writes, and `cpal` 0.18.2 drives audio output. `ringbuf` queues live events and `triple_buffer` exchanges playback plans and reports. `midly` processes MIDI files. `sha2` verifies trusted script digests. Python 3.10+ runs scripts in separate processes. |
| [velto-ui](../../ui/Cargo.toml) | Desktop window | egui and eframe 0.36.2 render native windows through wgpu. Serde and the protocol library carry settings and snapshots. Windows file dialogs use `rfd`. |
| [velto](../../cli/Cargo.toml) | CLI and MCP stdio bridge | Uses the protocol crate and `serde_json` for both modes. One executable handles both. |

## From the launcher to the first frame

Run these commands at the repository root in PowerShell on Windows. The launcher expects `.exe` files. The last line opens the bundled example for editing. Use `-Project` with a copy to keep the original intact.

```powershell
cargo build --workspace --locked
.\tools\Start-Velto.ps1
```

1. [Start-Velto.ps1](../../tools/Start-Velto.ps1) looks for three programs in `target/debug`. If any is missing, it builds the workspace. Build explicitly after source changes because the script checks for file existence.
2. The [engine](../../engine/src/main.rs) requires an existing `.velto` file and a settings path ending in `.json`. It binds a loopback port and opens a session. The launcher starts the GUI only after a successful CLI `status` probe while the engine is still running. The probe can succeed with invalid project text or settings. Check `result.document.error` and `result.settings_error` in `get`.
3. The [GUI](../../ui/src/main.rs) starts its network worker, creates the main window and renders egui panels. Detached panels have separate native windows. The first `play`, `note_on` or `chord` with a valid arrangement attempts to open the default output device. You can inspect and edit without one.

## Configuration and development tools

The launcher accepts `-Project`, `-Port`, and `-Settings`. Relative arguments resolve from the caller's directory. The launcher locates the bundled example and binaries from its own path. Closing the GUI leaves the engine running. Ctrl+C in the launch terminal ends the launcher and stops its engine. See [client connections](INTEGRATIONS.md) for settings paths and timeouts.

Cargo runs rustfmt and Rust tests. Python 3.10+ runs the end-to-end harness using the standard library. Only documentation checks require [markdown-it-py](../../tools/requirements-docs.txt). Follow the [test instructions](TESTING.md) for the exact commands.

The optional [documentation review tool](../../.agents/skills/review-docs/references/tooling.md) uses Git, PowerShell 7, Node.js 22.13 or later, and npm. It keeps dependencies and review sessions under `tmp/review-docs/` in each worktree.

## Check the build yourself

- [Workspace profiles](../../Cargo.toml) disable debug information in development builds and set the engine's development optimization level to 1.
- [The documentation workflow](../../.github/workflows/docs.yml) uses Python 3.12 on Ubuntu. To see the resolved versions of direct Rust dependencies, run `cargo tree --workspace --depth 1 --locked`.
