# Rust line coverage without audio tests

English | [中文](coverage.zh.md)

Use [rust_coverage.py](../tools/rust_coverage.py) to measure a reviewed subset of the CLI, engine, protocol and UI. The tool runs local unit tests with Rust source instrumentation. It starts no Velto server, opens no port and requires no project path. File and settings tests use temporary fixtures. Coverage has no pass threshold.

## Run the measurement

Use Python 3.10 or later and a Rust toolchain that builds the locked workspace. Install the LLVM tools for that toolchain once. The script looks next to the active compiler's target libraries and checks both LLVM versions. It does not change the default toolchain.

```powershell
rustup component add llvm-tools-preview
python .\tools\rust_coverage.py --list
python .\tools\rust_coverage.py
```

The first build can take several minutes. Both commands ask Cargo to build the tests with the lockfile and `-C instrument-coverage`. With `--list`, the script prints the selected and skipped names without running the tests. To measure coverage, it runs each reviewed unit test binary with exact name filters. The run fails if a listed test disappears, is ignored or fails, or if the profile or source data is missing.

## Read the report

The script prints the new report directory under `target/coverage/run-*/`. Each run uses fresh temporary profiles, separate from test discovery and earlier runs. Runs in this checkout share only the instrumented build cache in `target/coverage/build/`. The script keeps that cache separate from normal Cargo output and the executables used by the end-to-end tests.

| File | Contents |
| --- | --- |
| `report.txt` | Covered lines, measured lines and percentage per source file, per package directory and in total. |
| `report.json` | The same counts under `files`, `packages` and `total`, plus Rust and LLVM versions, host and test names grouped by selection. |
| `lcov.info` | Line counts for the same sources with repository-relative paths. |

LLVM reports an execution count for each measured line in the selected sources. The script counts each distinct line once, even if its count is zero. A positive count adds one hit. The script excludes inline test modules and test-only methods. For total coverage, it divides all hits by all measured lines. Use the same scope, compiler and target when comparing runs because each can change which lines LLVM measures.

## Maintain the scope

[coverage_scope.json](../tools/coverage_scope.json) lists exact test names and source files separately. New names and files stay out until reviewed. Check the test body, its helpers and the commands it submits before adding it. Run the following checks after changing the lists.

```powershell
python -m unittest discover -s tools -p test_rust_coverage.py
python .\tools\rust_coverage.py --list
python .\tools\rust_coverage.py
```

- Tests cover text parsing and edits, file handling, MIDI data, preferences, script workers, condition evaluation, MCP forwarding and local UI gestures. The selection includes templates, cross-track edits, event filtering, Tap Tempo, custom panels and keyboard layers. The keyboard tests record messages in memory. Audio, devices, DSP, playback, WAV, routing tests, transport controls and live end-to-end tests are excluded. Some exclusions have unrelated names, including reopening a project after a seek and a script snapshot that queues transport commands.
- The denominator covers only the reviewed production files. It omits dependencies, tests, audio sources and mixed files such as the session command dispatcher, routing model and UI transport handlers. A safe test can exercise a mixed file without adding that file to the denominator.
- Parsing validates track references. Installing an edit checks loop bounds and checks for pending live input, an open stream or an export job. Clip queries can inspect an empty pitch curve index. Project changes can clear a cached preview or check that the media pool is empty. Decoding samples and processing clips remain outside this test scope. Before writing a report, the script checks the LLVM counts in the engine's audio files for unexpected execution beyond these checks. If it reports a source location, review the affected tests and the code at that location. These files never contribute to coverage totals.
