# Fixed bus maps rejected sparse plug-in routes

English | [中文](9cdf14b5-c071-4bf4-9223-4930d7116335-sparse-plugin-buses.zh.md)

## Requirement and failure

The new requirement is to connect any supported auxiliary bus without wiring the ones before it. For example, a VST2 instrument with 64 output pins needs just one auxiliary return to use the main pair and pins 63–64. The former project limits rejected tap 31 even though the track needed only one send. CLAP had no auxiliary routes at all.

The project used bus numbers as bit positions. The graph and worker reserved fixed arrays, and the controls inferred available ports from the format. Raising one limit left the other checks in place. Allocating up to the highest project address would also let a single offline send dictate the size of a real-time buffer.

## Separate addresses, connections and storage

- [Routing](../../protocol/src/routing.rs) sorts and deduplicates positive auxiliary addresses separately for inputs and outputs. The [graph](../../engine/src/audio/graph.rs) resolves each edge to a compact slot before processing. A change from bus 1 to bus 31 needs a new worker even when the slot count stays at one.
- [IPC 19](../../engine/src/plugins/host/ipc.rs) validates the selections, mapping size and [ring strides](../../engine/src/plugins/host/shared/ring.rs). Swapping the input and output counts can leave the total byte count unchanged. Reject either wrong stride. Read all inputs before reusing slots for outputs.
- Native storage still accounts for unused ports. [VST2](../../engine/src/plugins/host/vst2/pins.rs) preserves distinct pin buffers. [CLAP](../../engine/src/plugins/host/clap/buffers.rs) maps enumeration indices to mono or stereo buffers. [VST3 ABI 8](../../engine/src/plugins/host/native/bus_plan.h) negotiates stereo only on connected audio buses and rejects active control voltage buses. Validate each native budget separately from the shared mapping.
- The [selectors](../../ui/src/plugins/parts.rs) use reported counts or a matching successful VST2 declaration. Keep saved routes when the layout is unknown. The last pair in the example is OUT 32, independent of the part’s MIDI channel.

## Static verification and remaining checks

Source review traced tap 31 to auxiliary slot 0 when it is the only return. The main path remains separate. The [routing cases](../../protocol/src/routing/vst2.rs) and [graph cases](../../engine/src/audio/graph.rs) cover high addresses and shared slots. Check `stereo_bus_metadata_` for mismatched mappings and budget failures, [`clap_ports_`](../../engine/src/plugins/host/clap/tests.rs) for port declarations and note selection, [`velto_vst3_bus_plan_test`](../../engine/src/plugins/host/native/bus_plan_test.cpp) for negotiation and isolation, and [`sparse_mixer_`](../../ui/src/panels/routing.rs) for selection and layout changes.

These checks were read only. Compilation, regression runs, native compatibility, interactive routing, audio and export remain unverified.

Related cases · [A rejected VST2 layout hides the processor identity](2efaac68-6c22-4f17-b527-6b6a7f52faff-vst2-layout-identity.md) · [A shared instrument return duplicates an existing send](2ec4b68c-4e20-4172-ab11-9e31fc4d0b6e-duplicate-instrument-return.md)
