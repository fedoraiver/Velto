# CLAP effects with unused note inputs failed to load

English | [中文](961bbfd8-9a91-4117-b122-505a09c25f5f-clap-effect-note-inputs.zh.md)

## Trigger and requirement

On Windows, 24 approved CLAP launches between `case0211` and `case0235` failed with `CLAP effects with note inputs are unsupported` at `a1cf89c4`. These included FabFilter Pro-L 2 and Pro-Q 4 and Riverflux RF-73 EQ, RF-738 STRIP and RF-750 EQ. The failure occurred before playback.

**Requirement change.** The host previously excluded effects that declared any note input. Allow an audio effect to expose unused note inputs while keeping its main audio and sidechain routes. This adds no note routing to effects.

## Cause and fix

[Note port selection](../../engine/src/plugins/host/clap/ports.rs) rejected every effect with a nonzero note input count. Simply selecting a target would make [instance inspection](../../engine/src/plugins/host/clap/mod.rs) report an instrument and the [processor](../../engine/src/plugins/host/clap/process.rs) deliver track notes.

The worker checks the selected [factory and instance descriptors](../../engine/src/plugins/clap.rs) before deciding the role. An explicitly declared effect requires a main audio input. An instrument declaration on only one side cannot turn a processor with audio inputs into an effect. The worker checks the count, readable records, IDs and dialect masks of all note inputs. It selects a note target only for instruments. Note outputs remain unsupported.

## Verification and remaining work

Static review traced the original rejection in the launch log and confirmed that an absent target skips note, expression and MIDI generation while parameter events remain independent. The [port tests](../../engine/src/plugins/host/clap/tests.rs) cover effects in the first and later stages, distinct main and sidechain samples, invalid declarations and conflicting roles. The [descriptor test](../../engine/src/plugins/clap.rs) checks exact ID and version matching.

The Windows integration run used Rust build `2da244ff`. The official bridge build was `6b370eee`, though CLAP runs independently of that bridge. MCP placed all 32 CLAP devices by pinned fingerprint and class ID. Each native launch received one-time local approval through the CLI. MCP confirmed that all 32 instances were running. All were then stopped and removed successfully.

All 30 effects reported `instrument: false` and `audio_inputs > 0`. Pro-L 2 and Pro-Q 4 each reported two input buses and one output bus. The [two instruments](a8d52455-5468-4f79-9c86-62f89d686c8d-clap-instrument-inputs.md) retained their instrument role. The run did not exercise playback or editors, so audio routing and event delivery in the installed effects remain unverified.

On macOS at `2da244ff`, `cargo test --no-run` compiled the tests for both binary targets and the workspace build passed. All 13 `clap_ports_` tests, one `clap_instance_role_` test and one `descriptor_role_` test passed. The macOS run did not load any installed CLAP plug-ins.
