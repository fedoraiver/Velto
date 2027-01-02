# Size checks missed CLAP callback type differences

English | [中文](2dff49e3-e51b-41e5-8e6e-f38afef9b9f0-clap-callback-types.zh.md)

## Trigger and cause

The new requirement was to generate Rust bindings from the official CLAP headers. Comparing the declarations at `02a28722` with [the factory](../../tools/clap/include/clap/factory/plugin-factory.h), [streams](../../tools/clap/include/clap/stream.h) and [GUI](../../tools/clap/include/clap/ext/gui.h) revealed a separate type error. No runtime failure was observed in this review.

The scanner and fixture each described the factory independently. The scanner used opaque pointers in place of typed host and plug-in pointers. The worker used byte pointers for stream callbacks that take C `void` pointers and erased several GUI callback signatures. Some extension tables represented function pointers as non-null Rust functions, so a missing callback could invalidate a Rust reference before the worker could reject it. These differences leave the table size unchanged.

## Correction and verification

The [shared bindings](../../engine/src/plugins/clap_ffi/mod.rs) retain typed pointers and nullable callbacks. The [worker](../../engine/src/plugins/host/clap/mod.rs) checks required callbacks before use. The [state adapter](../../engine/src/plugins/host/clap/state.rs) converts stream buffers to byte pointers only inside the bounded copy. When [updating CLAP](../clap-bindings.md), keep the [callback type checks](../../tools/clap/check.rs) alongside the generated layout assertions.

Generation from the pinned headers agreed for Windows x64 and macOS arm64 after accounting for enum signedness. On Windows, regenerating in a temporary copy produced identical bytes. The checker rejected a modified header and a stale binding. Separate changes to a record layout and the `reset` calling convention failed metadata compilation with `E0080` and `E0308` respectively. Product builds, native macOS compilation and runtime behavior were outside this static check.

The integrated tests at `0a72cebb` compiled on Windows x64 and macOS arm64. On each platform, 29 CLAP checks passed in addition to the test for an idle CLAP reset. These covered port metadata, note and expression messages, editor reuse, product identity and fallback controls. The macOS production dependency list included the generated declarations and Cocoa adapter. These were memory-only checks. They did not load a vendor plug-in, open a native editor or play audio.
