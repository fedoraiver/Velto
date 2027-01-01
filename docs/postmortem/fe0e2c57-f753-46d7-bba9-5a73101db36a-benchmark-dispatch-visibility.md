# Tests compile but the benchmark example cannot dispatch

English | [中文](fe0e2c57-f753-46d7-bba9-5a73101db36a-benchmark-dispatch-visibility.zh.md)

## Symptoms and reproduction

Adding the private desktop path left the benchmark calling a method available only in test builds. A binary-only build missed the example.

## Cause and fix

The example includes engine modules under a different compilation context. Use the production socket dispatch entry with no trusted desktop identity. Keep the test helper private.

## Checks and limits

The integrated `cargo check --workspace --all-targets --locked --offline -j 1` passed with local engine optimization lowered for verification. No benchmark or audio workload was executed.

Source · [benchmark.rs](../../engine/examples/benchmark.rs) · `1ca1e37`

Related cases · [Isolated Cargo builds still wait on the same directory](5fafcd02-99bc-4299-b93c-7613e8afbe69-cargo-shared-intermediate-lock.md)

## Visibility inside the embedded engine

The ARA integration hit the same difference in module layout. The benchmark nests the engine under `engine`, so `pub(in crate::audio)` failed with E0433 even though the engine binary could resolve that path. The seven declarations in [offline authorization](../../engine/src/audio/ara/offline.rs) and [the hosted clock](../../engine/src/audio/graph/hosted.rs) now use `pub(in super::super)`. Both builds keep these helpers inside the audio module.

On Windows x64, `cargo test --workspace --locked --offline --no-run` passed at `1c2c0955` with the engine development optimization level set to 0. The separate tests for ARA clip routing, worker startup, archive recovery and editor grants also passed with synthetic inputs. These checks did not measure benchmark performance or exercise a vendor plug-in.

## Apple silicon modules in the example

The Apple silicon binary built, but compiling examples produced 20 E0433 errors. The microphone, Core Audio, native Rust snapshot and plug-in modules used absolute visibility paths. Restricting visibility relative to their enclosing modules keeps the same boundary under both roots. See [Core Audio](../../engine/src/audio/devices/coreaudio.rs) and [private snapshots](../../engine/src/scripts/rust/native/macos/snapshot.rs). The locked offline workspace build and `cargo test --workspace --locked --offline --no-run` passed on arm64. The benchmark was never run.

## Checking a main file under the benchmark module

The [worker binary guard](../../engine/src/plugins/host/worker/binaries.rs) repeated this error with an absolute host path. Its visibility now uses the enclosing modules in both layouts. The [synthetic image checks](../../engine/src/plugins/host/worker/binaries/tests.rs) cover live file identity, repeated slots, changed bytes and replacement. They cannot establish the identity of dependencies or prove verification before VST3 initialization.

The Windows x64 engine binary and benchmark example compiled together. All six synthetic image tests passed. The example was never run.
