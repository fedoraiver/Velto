# Testing Velto

English | [中文](TESTING.zh.md)

[Documentation](../README.md) · [Module map](STRUCTURE.md) · [Development guidelines](../../AGENTS.md)

## Pick a check by what changed

| Area | Test entry | What the test establishes |
| --- | --- | --- |
| Grammar and editing | [format.rs](../../engine/src/format.rs), [edit.rs](../../engine/src/edit.rs) | Parses forward references, validates ranges and line numbers, and preserves comments and CRLF during targeted edits. |
| File changes and preferences | [reload.rs](../../engine/src/reload.rs), [settings.rs](../../engine/src/settings.rs) | Exercises replacement, recovery, same-size edits, invalid settings, and protection against stale writes using temporary files. |
| Audio | [audio.rs](../../engine/src/audio.rs), [session.rs](../../engine/src/session.rs) | Steps through frames in memory to check seeking, silence, looping, the 64-voice limit, and handoff of the latest plan. At 44.1, 48, and 96 kHz, checks that `play` resumes on the last playable frame and restarts at the end. Graph tests check bus routing, cycle rejection, stable order and matching real-time and WAV samples. |
| Operation catalog and bridge | [api.rs](../../engine/src/api.rs), [mcp.rs](../../cli/src/mcp.rs) | Checks English descriptions and decodes sample requests for every tool. Checks tool forwarding and verifies that the bridge ignores an initialization notification and rejects an `op` override without forwarding either. |
| Local editor state | [editor.rs](../../ui/src/editor.rs) | Verifies that unsaved drafts keep their original revision and that the palette accepts parameters from the server catalog. |
| Shared live state | [e2e.py](../../tools/e2e.py), [live_tests.rs](../../ui/src/live_tests.rs) | Runs a real engine, CLI, and MCP bridge. With `--gui` it also clicks egui controls and checks the changes from another client. |

## Run the application checks

For [shared curves](../curve-links.md), run the following checks from the workspace root. The [cross-client test](../../tools/curve_tests.py) uses temporary projects, settings, trusted scripts and loopback ports. It checks CLI and MCP edits, script permissions, undo, reopening and MIDI file exchange. The two Rust tests check message order in a MIDI file and the timing of CC events in a mock receiver. None of these checks opens a device, plays the project or renders audio.

```powershell
cargo build --locked -j 1 -p velto-engine -p velto
python .\tools\curve_tests.py
cargo test --locked -j 1 -p velto-engine -- --exact session::midi::control_tests::controls_rounding_to_one_tick_keep_chronology_and_same_beat_wire_order audio::controls::tests::mock_cc_sink_follows_linked_chain_seams_without_broadcasting_note_overrides
```

For a non-audio integration run, build the workspace and run `python .\tools\e2e.py --no-audio --gui`. This runs settings, project editing, script permissions, transactions and keyboard input against a temporary engine. It skips transport, playback, DSP and file rendering. Omit `--gui` to skip the simulated desktop input.

Run from the workspace root. For a focused test, for example, use `cargo test -p velto-engine --locked audio::tests`. The complete sequence builds the executables before the Python harness uses them.

```powershell
cargo fmt --all --check
cargo test --workspace --locked
cargo build --workspace --locked
python .\tools\e2e.py --gui
```

1. Rust unit tests use `#[test]` and standard assertions. A normal workspace test run shows `live_gui_parity` as ignored because it needs a running private engine.
2. The Python harness starts the engine, CLI, and MCP bridge from `target/debug` with a temporary project, settings path, and port. It compares CLI and MCP catalogs and errors, checks that stale writes leave the file intact, and verifies edits, undo, redo, and transport state across clients. It also checks that the engine retains the last valid arrangement after a syntax error and clears the diagnostic after an external replacement with valid text. It also exercises file switching, routing, quantization, MIDI round trips and offline WAV export.
3. With `--gui` it sets `VELTO_TEST_PORT` and invokes the ignored test. For every tool the test compares the GUI worker's reply to a direct WebSocket `bad_request` response for an extra argument. It renders egui in memory, switches to Chinese, and seeks to beat 1.5 from Actions. The harness reads both changes back through MCP.

## Check the documentation

Activate the environment described in the [development guidelines](../../AGENTS.md). Run these checks after reviewing both editions and recording the changed sections.

```powershell
python -m unittest discover -s tools -p test_doc_sync.py
python .\tools\doc_sync.py
```

- [Checker tests](../../tools/test_doc_sync.py) create temporary repositories to exercise incomplete pairs, structural differences, link errors, and section hashes. [The checker](../../tools/doc_sync.py) then validates the actual workspace. `--list` reports drift without a failing exit code. Use the plain command for a pass or fail result. The checker compares link targets but leaves anchor resolution to [review-docs](../../.agents/skills/review-docs/references/tooling.md) and translation quality to reviewers.
- The [CI workflow](../../.github/workflows/docs.yml) runs these documentation checks on pushes and pull requests. The application checks above run separately. The workflow sets no coverage threshold.

## What still needs a manual check

The [GUI test](../../ui/src/live_tests.rs) exercises in-memory controls. The harness sends `play` only with an unexpected argument, so it never opens an audio device. The [audio tests](../../engine/src/audio.rs) exercise deterministic playback data. To verify window sizing, system fonts, or audible output on a specific device, use a project copy, a separate port, and a temporary `-Settings` path with the launcher.
