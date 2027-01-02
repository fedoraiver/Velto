# CLAP effects with unused note inputs failed to load

English | [中文](961bbfd8-9a91-4117-b122-505a09c25f5f-clap-effect-note-inputs.zh.md)

## Trigger and requirement

On Windows, 24 approved CLAP launches between `case0211` and `case0235` failed with `CLAP effects with note inputs are unsupported` at `a1cf89c4`. These included FabFilter Pro-L 2 and Pro-Q 4 and Riverflux RF-73 EQ, RF-738 STRIP and RF-750 EQ. The failure occurred before playback.

**Requirement change.** The host previously excluded effects that declared any note input. Allow an audio effect to expose unused note inputs while keeping its main audio and sidechain routes. This adds no note routing to effects.

## Cause and fix

[Note port selection](../../engine/src/plugins/host/clap/ports.rs) rejected every effect with a nonzero note input count. Simply selecting a target would make [instance inspection](../../engine/src/plugins/host/clap/mod.rs) report an instrument and the [processor](../../engine/src/plugins/host/clap/process.rs) deliver track notes.

The worker checks the selected [factory and instance descriptors](../../engine/src/plugins/clap.rs) before deciding the role. An explicitly declared effect requires a main audio input. An instrument declaration on only one side cannot turn a processor with audio inputs into an effect. The worker checks the count, readable records, IDs and dialect masks of all note inputs. It selects a note target only for instruments. Note outputs remain unsupported.

## Verification and remaining work

Static review traced the original rejection in the launch log and confirmed that an absent target skips note, expression and MIDI generation while parameter events remain independent. The [port tests](../../engine/src/plugins/host/clap/tests.rs) cover effects in the first and later stages, distinct main and sidechain samples, invalid declarations and conflicting roles. The [descriptor test](../../engine/src/plugins/clap.rs) checks exact ID and version matching. Compilation, test execution and a repeat of the approved launches without playback remain pending.
