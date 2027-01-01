# Testing Velto

English | [中文](TESTING.zh.md)

[Documentation](../README.md) · [Module map](STRUCTURE.md) · [Development guidelines](../../AGENTS.md)

## Pick a check by what changed

| Area | Test entry | What the test establishes |
| --- | --- | --- |
| Grammar and editing | [format.rs](../../engine/src/format.rs), [edit.rs](../../engine/src/edit.rs) | Parses forward references, validates ranges and line numbers, and preserves comments and CRLF during targeted edits. |
| File changes and preferences | [reload.rs](../../engine/src/reload.rs), [settings.rs](../../engine/src/settings.rs) | Exercises replacement, recovery, same-size edits, invalid settings, and protection against stale writes using temporary files. |
| Package entry and writeback | [Manager tests](../../manager/src/manager/tests.rs), [workspace tests](../../engine/src/package_workspace/tests.rs) | A mock launcher checks package-only paths, exclusive creation and owner claims. Temporary packages exercise stale replacements and preservation of unsaved work. |
| Audio | [audio.rs](../../engine/src/audio.rs), [session.rs](../../engine/src/session.rs) | Steps through frames in memory to check seeking, silence, looping, the 64-voice limit, and handoff of the latest plan. At 44.1, 48, and 96 kHz, checks that `play` resumes on the last playable frame and restarts at the end. Graph tests check bus routing, cycle rejection, stable order and matching real-time and WAV samples. |
| Operation catalog and bridge | [api.rs](../../engine/src/api.rs), [mcp.rs](../../cli/src/mcp.rs) | Checks English descriptions and decodes sample requests for every tool. Checks tool forwarding and verifies that the bridge ignores an initialization notification and rejects an `op` override without forwarding either. |
| Local editor state | [editor.rs](../../ui/src/editor.rs) | Verifies that unsaved drafts keep their original revision and that the palette accepts parameters from the server catalog. |
| Shared live state | [e2e.py](../../tools/e2e.py), [live_tests.rs](../../ui/src/live_tests.rs) | Runs a real engine, CLI, and MCP bridge. With `--gui` it also clicks egui controls and checks the changes from another client. |

## Check plug-in history without audio

Use Windows x64 with Python 3.10 or later. Open a separate PowerShell session at the workspace root to keep the Cargo directory settings local to these checks. Verify that all three test names appear in the output. Other targets omit the silent VST3 worker.

```powershell
$env:CARGO_TARGET_DIR = Join-Path $PWD 'target/history-validation'
$env:CARGO_BUILD_BUILD_DIR = Join-Path $PWD 'target/history-build'
cargo test --locked -j 1 -p velto-engine -- --exact --test-threads=1 `
  session::plugin_history::parameters::tests::timeline::six_edits_round_trip_across_loopback_clients_and_the_silent_worker `
  session::plugin_history::parameters::tests::timeline::rejected_changes_preserve_redo_until_an_offline_branch_is_committed `
  session::plugin_editor::bindings::tests::private_matches_restore_the_first_gesture_without_recording_an_echo
```

The [timeline tests](../../engine/src/session/plugin_history/parameters/tests/timeline.rs) open two loopback WebSockets with CLI and MCP labels. Both use one engine session with a temporary project, settings and adapter registry. The offline adapter requires a manifest hash check and a `plugins.load` grant. A separate trusted manifest pins the Python action by hash, exposes it to MCP and grants project and plug-in read and write permissions.

1. Move a clip from beat 0 to beat 4.
2. Move an LFO point through three positions in one simulated editor gesture. The project's depth automation remains independent.
3. Set the offline effect's public mix parameter to 0.75.
4. Raise track gain from −9 to −3 dB.
5. Preview a module move from the MCP connection, then invoke the trusted action and compare its commit with the preview.
6. Recall a saved instrument preset with different component and controller bytes.

The clients alternate six undos and six redos. Each step checks identities, positions, source text, both streams and history availability. A separate case rejects the same script without `plugins.write`, stale revisions, incompatible presets and revoked bindings. It then forces a failed restore, retries offline and replaces the redo branch. The [frame test](../../engine/src/session/plugin_editor/binding_tests.rs) sends simulated matches through the private binding channel and checks that restoring the first gesture adds no history entry.

These tests use synthetic data and a test worker without native loading or processing. They open no system window or audio device and do not run the standalone CLI, MCP bridge or a real plug-in.

After building the desktop workspace, run `python tools/plugin_tests.py` on Windows x64 to check the separate CLI and MCP programs. This [catalog check](../../tools/plugin_tests.py) places inert VST3 and CLAP headers in two temporary directories. It verifies the directory grant for each format and alternates clients to add a CLAP device, undo, redo and reopen the project. Neither discovery nor restart grants permission to load a module.

## Run the application checks

With debug builds of `velto-engine` and `velto-cli` available, run `python .\tools\keymap_tests.py` from the workspace root. The [keyboard preset test](../../tools/keymap_tests.py) uses a temporary project, a separate settings file and a free loopback port. The CLI and MCP preview, save and activate a user preset. A trusted Python action looks up a shortcut by command and edits it. The test checks that the engine rejects unauthorized requests and writes with a stale `settings_version`. The first restart verifies the edit and the removal of another shortcut. The second verifies that an explicitly cleared list stays empty. Each session checks that the project file, revision and availability of undo and redo stay unchanged.

For [shared curves](../curve-links.md), run the following checks from the workspace root. The [cross-client test](../../tools/curve_tests.py) uses temporary projects, settings, trusted scripts and loopback ports. It checks CLI and MCP edits, script permissions, undo, reopening and MIDI file exchange. The two Rust tests check message order in a MIDI file and the timing of CC events in a mock receiver. None of these checks opens a device, plays the project or renders audio.

```powershell
cargo build --locked -j 1 -p velto-engine -p velto
python .\tools\curve_tests.py
cargo test --locked -j 1 -p velto-engine -- --exact session::midi::control_tests::controls_rounding_to_one_tick_keep_chronology_and_same_beat_wire_order audio::controls::tests::mock_cc_sink_follows_linked_chain_seams_without_broadcasting_note_overrides
```

For a non-audio integration run, build the workspace and run `python .\tools\e2e.py --no-audio --gui`. This runs settings, project editing, script permissions, transactions and keyboard input against a temporary engine. It skips transport, playback, DSP and file rendering. Omit `--gui` to skip the simulated desktop input.

Run these commands from the workspace root. To run the tests in the engine's `audio::tests` module, use `cargo test -p velto-engine --locked audio::tests`. The full sequence builds the executables before the Python script starts them.

```powershell
cargo fmt --all --check
cargo test --workspace --locked
cargo build --workspace --locked
python .\tools\e2e.py --gui
```

1. Rust unit tests use `#[test]` and standard assertions. A normal workspace test run shows `live_gui_parity` as ignored because it needs a running private engine.
2. The Python script starts the engine, CLI and MCP bridge from Cargo's debug directory, normally `target/debug`. It uses an isolated project, settings path and port. For package tests, pass a temporary `.veltopack` at startup and restrict simulated source changes to its working copy. Compare the CLI and MCP catalogs and errors. Check that stale writes leave the source intact. Verify edits, undo, redo and transport state across clients. A syntax error should preserve the last valid arrangement. Replacing the working text with valid source should clear the diagnostic. The full run also exercises routing, quantization, MIDI round trips and offline WAV export.
3. With `--gui` it sets `VELTO_TEST_PORT` and invokes the ignored test. For every tool the test compares the GUI worker's reply to a direct WebSocket `bad_request` response for an extra argument. It renders egui in memory, switches to Chinese, and seeks to beat 1.5 from Actions. The script reads both changes back through MCP.

## Check the documentation

Activate the environment described in the [development guidelines](../../AGENTS.md). Run these checks after reviewing both editions and recording the changed sections.

```powershell
python -m unittest discover -s tools -p test_doc_sync.py
python .\tools\doc_sync.py
```

- [Checker tests](../../tools/test_doc_sync.py) create temporary repositories to exercise incomplete pairs, structural differences, link errors, and section hashes. [The checker](../../tools/doc_sync.py) then validates the actual workspace. `--list` reports drift without a failing exit code. Use the plain command for a pass or fail result. The checker compares link targets but leaves anchor resolution to [review-docs](../../.agents/skills/review-docs/references/tooling.md) and translation quality to reviewers.
- The [CI workflow](../../.github/workflows/docs.yml) runs these documentation checks on pushes and pull requests. The application checks above run separately. The workflow sets no coverage threshold.

## What still needs a manual check

The [GUI test](../../ui/src/live_tests.rs) exercises in-memory controls. The test script sends `play` only with an unexpected argument, so it never opens an audio device. The [audio tests](../../engine/src/audio.rs) exercise deterministic playback data. To verify window sizing, system fonts, or audible output on a specific device, use a separate `.veltopack` created with `pack_project`, a separate port, and a temporary `-Settings` path with the launcher.
