# Non-audio performance benchmarks

English | [中文](performance.zh.md)

For the desktop, see [Headless studio checks and frame timings](gui-benchmark.md). Its separate runner needs only the UI test binary.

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

Rust measures elapsed time with `Instant`. For commands the timer starts with a decoded request and ends after `Session::dispatch` serializes the response. Compilation, startup, fixture generation, session setup, request preparation and response checks are outside the timer. Failed checks stop the run.

## Read the report

Each case discards 10 warmups and records 51 samples by default. `batch_ns` holds elapsed nanoseconds per sample. Divide by `batch` to obtain nanoseconds per operation. The median averages the two central values for even counts. The p95 uses the value at rank `ceil(0.95 × samples)` counting from one. For conditions this is the p95 of batch averages. Every other sample times one operation.

The JSON records the Git commit and working tree state, OS, CPU, Rust version, input scale and raw samples. `comparison.cases` gives the previous timings and percentage changes for both statistics. Positive values mean slower. There is no pass/fail threshold. The runner rejects incompatible methods, driver hashes, sample counts, case sets and input sizes. Environment differences produce a warning.

Compare repeated runs under similar load. Background builds, file watchers, filesystem caches and CPU scheduling can change these numbers, especially p95. These measurements exclude network and GUI latency.

## Same-code comparison

The [sample report](performance-sample.json) contains the second run's raw samples and the first run's median and p95 for all 11 cases. Both runs used the engine and protocol from `3f8fb74` on Windows x64 with an Intel Core i5-13400 and Rust 1.100.1. The benchmark files were still uncommitted, so `dirty` is true.

Other builds were running. With the same code, the median for parsing 1,024 rows fell from 18.10 to 6.50 ms while the first page query rose from 13.16 to 15.66 ms. These changes show how much timing varied between runs. Record a fresh baseline on a quiet machine before drawing conclusions about a code change.
