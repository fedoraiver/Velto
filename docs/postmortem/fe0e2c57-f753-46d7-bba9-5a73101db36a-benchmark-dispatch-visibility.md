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
