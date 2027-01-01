# An empty worker can outlive the request that reserved it

English | [中文](f8ca4df1-5e41-4e98-b1e3-a37905559b10-worker-checkout.zh.md)

## Trigger and symptoms

An approval captured before process checkout could still appear valid after a source edit, desktop replacement or a slow cold creation. Restart also read saved state before the local decision. An unchanged revision alone cannot prove that the same desktop still owns the start.

## Cause and fix

The [session](../../engine/src/session/plugin_host.rs) keeps the original instance, desktop connection and grant epoch. The [host](../../engine/src/plugins/host/mod.rs) checks project and chain identity again, then reads restart state after approval. The [checkout](../../engine/src/plugins/host/ipc/prewarm.rs) consumes the reservation once and rechecks around acquisition and cold creation. A denied request stops. The host never retries after sending `Start`.

## Checks and limits

The [checkout regressions](../../engine/src/plugins/host/ipc/prewarm/tests.rs) inject changing decisions at each transition. The session regression also replaces a desktop at epoch zero. No child processes, process benchmarks or vendor code were run.

The first integrated build reported E0063 and E0277. Two [recovery fixtures](../../engine/src/plugins/host/ipc/tests.rs) still used the former approval fields and a boolean. The fixtures now specify the project, replacement generation and an empty reservation. The callback checks the original revision and instance. These two subprocess cases are compile-only.

All three checkout checks and the two host decision cases passed on Windows x64. Both recovery fixtures compiled.
