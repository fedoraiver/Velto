# A native audio input made a CLAP instrument look like an effect

English | [中文](a8d52455-5468-4f79-9c86-62f89d686c8d-clap-instrument-inputs.zh.md)

## Trigger and cause

At `a1cf89c4`, a Windows placement of Surge XT (`org.surge-synth-team.surge-xt`) passed native approval but failed to load with `case0239: CLAP effects with note inputs are unsupported`. Discovery reported an instrument. [Port inspection](../../engine/src/plugins/host/clap/mod.rs) treated any positive audio input count as an effect before reading the first port's main flag. The error alone established neither that flag nor the exact count.

**Defect.** The worker used one count for both the native buffer array and the project's input routes. The [CLAP port declaration](https://github.com/free-audio/clap/blob/main/include/clap/ext/audio-ports.h) reserves index zero for a main port if present. The [process contract](https://github.com/free-audio/clap/blob/main/include/clap/process.h) requires an array entry for every declared port. Dropping the inputs would break that contract. Treating input zero as a routed main bus could pass track audio into an instrument.

## Role and routing

For devices with audio inputs, the [classifier](../../engine/src/plugins/host/clap/ports.rs) requires the selected [factory and live instance](../../engine/src/plugins/clap.rs) to agree on an explicit instrument role before admitting an instrument. It still requires the first processor position, a compatible note input and a main audio output. An instrument claim on only one side fails. [Effects with unused note inputs](961bbfd8-9a91-4117-b122-505a09c25f5f-clap-effect-note-inputs.md) keep their own audio routing.

The [buffer plan](../../engine/src/plugins/host/clap/buffers.rs) rejects instruments with a main audio input or a requested input route. It charges every non-main input against the auxiliary budget. Each native channel has a separate plane cleared for the current block. The worker reports zero routable inputs to the [layout check](../../engine/src/plugins/host/ipc.rs) and preserves native counts and indices for the [processor](../../engine/src/plugins/host/clap/process.rs). Sparse output routing is unchanged. See [sparse plug-in bus storage](9cdf14b5-c071-4bf4-9223-4930d7116335-sparse-plugin-buses.md).

## Verification and remaining work

The Windows probe of the pinned Surge XT module exited successfully without activation or processing. Both descriptors reported only the instrument role. Input ID 32768 was stereo, had flags 0 and paired with main output ID 1. Outputs 2 and 3 were also stereo. The sole note input had ID 32, dialect mask 7 and preference 1. There were no note outputs.

Static review confirmed that the processor takes its native input count from the prepared slice. The [port tests](../../engine/src/plugins/host/clap/tests.rs) reproduce the observed layout and check independent planes, a sparse return, two blocks of silence and rejection of main inputs, invalid declarations and input routes. The [budget test](../../engine/src/plugins/host/clap/buffers.rs) checks that the first silent port counts before allocation.

The Windows integration run used Rust build `2da244ff` and the official bridge build `6b370eee`. CLAP does not depend on that bridge. MCP placed all 32 CLAP devices by pinned fingerprint and class ID. Each native launch received one-time local approval through the CLI. MCP confirmed that all 32 instances were running. All were then stopped and removed successfully.

Surge XT (`case0239`) reported `instrument: true`, `audio_inputs: 0` and `audio_outputs: 3`. Its native stereo input remained unavailable to project routing. Vital reported `instrument: true`, `audio_inputs: 0` and `audio_outputs: 1`. All 30 effects reported `instrument: false` and `audio_inputs > 0`. The run covered loading and layout inspection only. Playback and editor behavior remain unverified.

On macOS at `2da244ff`, `cargo test --no-run` compiled the tests for both binary targets and the workspace build passed. All 13 `clap_ports_` tests, one `clap_instance_role_` test and one `descriptor_role_` test passed. The simulated Surge XT layout retained one native input, zero routable inputs and three outputs. Its input planes were cleared independently across two blocks. The macOS run did not load any installed CLAP plug-ins.
