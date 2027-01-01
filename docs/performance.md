# Non-audio performance benchmarks

English | [中文](performance.zh.md)

For the desktop, see [Headless studio checks and frame timings](gui-benchmark.md). Its separate runner builds the UI test binary with Cargo in offline mode.

## Record and compare runs

Use Python 3.10 or later, Git and the workspace Rust toolchain. The [runner](../tools/benchmark.py) uses the Python standard library and runs a single [Rust example](../engine/examples/benchmark.rs) with `cargo run --release --locked`. Run the following from the repository root. For a code change, run the first command before the change and the second after it on the same machine.

```powershell
python .\tools\benchmark.py --output .\target\baseline.json
python .\tools\benchmark.py --baseline .\target\baseline.json --output .\target\current.json
python -m unittest discover -s tools -p test_benchmark.py
```

Relative input and output paths follow the caller's working directory. Without `--output`, the runner writes `target/benchmark.json` under the repository root. Give the baseline and the new report distinct paths. To change the sample count, pass the same `--warmups` and `--samples` on both runs.

## What each case measures

The example generates a deterministic one-track, one-clip project with explicit note IDs. Each note row contributes one note per repetition. The command cases share a temporary 1,024-note project and private settings file. They call the session directly without opening a port, accessing the user's project, opening an audio device, playing or rendering.

| Case | Input and timed work |
| --- | --- |
| `parse/<rows>x<repeat>` | Parse 64, 1,024 or 16,384 explicit note rows once, or expand 64 rows 256 times. The last two cases produce the same number of notes. |
| `preview/1`, `preview/128` | Preview one transaction with 1 or 128 consecutive velocity updates by occurrence ID on the same clip. Includes staging, reparsing, the on-disk source check and the full preview response. The source and revision must remain unchanged. |
| `context/32` | Resolve 32 occurrence IDs with `get_context`, requesting only the selection. |
| `query/0`, `query/960` | Return the first or last 64 notes, projecting `id` and `velocity`. Both requests count every matching note for `total`. |
| `condition/simple`, `condition/compound` | Evaluate a single focus flag or a compound shortcut rule with Boolean, string and numeric checks. Each timed batch contains 2,048 evaluations to reduce timer overhead. |

Rust measures elapsed time with `Instant`. For commands the timer starts with a decoded request and ends after `Session::dispatch_socket` serializes the response. Compilation, startup, fixture generation, session setup, request preparation and response checks are outside the timer. Failed checks stop the run.

## Read the report

By default, each case discards 10 warmups and records 51 samples. `batch_ns` holds elapsed nanoseconds per sample. Divide by `batch` to get nanoseconds per operation. With an even sample count, the median averages the two middle values. The 95th percentile (p95) is the value at rank `ceil(0.95 × samples)`, counting from one. For conditions, the runner computes p95 over batch averages. Each sample in the other cases times one operation.

The JSON records the Git commit and working tree state, OS, CPU, Rust version, input scale and raw samples. `comparison.cases` gives the previous timings and percentage changes for both statistics. Positive values mean slower. There is no pass/fail threshold. The runner rejects incompatible methods, driver hashes, sample counts, case sets and input sizes. Environment differences produce a warning.

Compare repeated runs under similar load. Background builds, file watchers, filesystem caches and CPU scheduling can change these numbers, especially p95. These measurements exclude network and GUI latency.

## Same-code comparison

The [sample report](performance-sample.json) contains the second run's raw samples and the first run's median and p95 for all 11 cases. Both runs used the engine and protocol from `3f8fb74` on Windows x64 with an Intel Core i5-13400 and Rust 1.100.1. The benchmark files were still uncommitted, so `dirty` is true.

Other builds were running. With the same code, the median for parsing 1,024 rows fell from 18.10 to 6.50 ms while the first page query rose from 13.16 to 15.66 ms. These changes show how much timing varied between runs. Record a fresh baseline on a quiet machine before drawing conclusions about a code change.

## Compare several rounds offline

[Silent baseline](../tools/silent_baseline.py) reads saved results without starting Velto or running tests. Each `--round` represents an independent capture of the same build, workloads and machine conditions. Use at least two rounds per report. For example, use two Mixer logs per build, one per round. Save each report to a new path.

```powershell
python .\tools\silent_baseline.py --help
python .\tools\silent_baseline.py --round before.json a.log --round before.json b.log --output base.json
python .\tools\silent_baseline.py --round after.json c.log --round after.json d.log --baseline base.json --regression-pct 10 --output report.json
```

- For logs, use the exact test names and context JSON example in `--help`. Capture each test's standard output in its own UTF-8 `.log` or `.txt` file with `--exact --include-ignored --format pretty --color never --show-output`. Capturing all six tests requires Windows x64. Supply one context file per round. Here `before.json` and `after.json` describe the corresponding builds. Record the actual environment, commit, working tree state, load and fixture settings.
- Each round can also include one timing JSON from each of [the engine](../tools/benchmark.py) and [the GUI](../tools/gui_benchmark.py). Pass actual load notes via `--conditions` when running `gui_benchmark.py`. If the report contains the default `unspecified`, record a new run with load notes. Use `silent_baseline.py --conditions` to supply missing load notes for engine reports. These notes must match any already in the inputs. The engine retains ns/op and the GUI ns/frame. JSON-only rounds need no separate context.
- Compare equal round counts under matching conditions. Keep the method, unit, batch size and workload identical for each common case. The tool recomputes the median and p95 from pooled samples. For a stage that already reports a summary, each round contributes that summary once. With fewer than 20 samples, `*` marks a p95 at the maximum rank.

`measured` reports elapsed time inside each fixture, with separate timings for the first layout and the next frame. `proxy` marks simulated editor timing. The tool does not measure how long a native editor takes to respond to a click or appear on screen. Exit code 1 means a case disappeared or either statistic rose by more than the threshold, which defaults to 0%. Repeat the measurement under stable load before attributing a change to code. Exit code 2 signals an input or output error.
