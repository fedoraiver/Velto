# 037 · Tests compile but the benchmark example cannot dispatch

English | [中文](037-benchmark-dispatch-visibility.zh.md)

## Symptoms and reproduction

Adding the private desktop path left the benchmark calling a method available only in test builds. A binary-only build missed the example.

## Cause and fix

The example includes engine modules under a different compilation context. Use the production socket dispatch entry with no trusted desktop identity. Keep the test helper private.

## Checks and limits

The integrated `cargo check --workspace --all-targets --locked --offline -j 1` passed with local engine optimization lowered for verification. No benchmark or audio workload was executed.

Source · [benchmark.rs](../../engine/examples/benchmark.rs) · `1ca1e37`

Related cases · [036](036-cargo-shared-intermediate-lock.md)
