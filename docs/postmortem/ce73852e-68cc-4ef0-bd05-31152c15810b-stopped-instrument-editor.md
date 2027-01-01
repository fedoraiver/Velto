# Native instrument previews could receive no processing while stopped

English | [中文](ce73852e-68cc-4ef0-bd05-31152c15810b-stopped-instrument-editor.zh.md)

## Trigger and evidence

The user heard Ample Ethno U through Velto's keyboard but heard nothing when clicking its own keys or strings. The embedded view showed a string and fret tooltip. That establishes hover feedback only. The plug-in decides whether a press starts an internal voice.

With transport stopped, no live voices, no monitoring and no remaining tail, [Playback::mix](../../engine/src/audio.rs) skipped the graph. The [worker](../../engine/src/plugins/host/ipc.rs) could still dispatch window messages, but its processor only consumed submitted fragments. An internal audition need not create a Velto input event. The [foreground session](../../engine/src/session/realtime.rs) could also have released the output. This identifies a host-side gap. The specific plug-in's click handling and output selection remain unknown.

## Wake the existing route

The [worker's mouse observer](../../engine/src/plugins/host/worker/mouse.rs) watches only its own UI thread. Both window modes retain the [verified native frame](../../engine/src/plugins/host/worker/placement.rs) and its children. A left press on any visible instrument control can request processing. Opening, focus and hovering alone cannot. Private IPC 13 introduced a [coalesced activity flag](../../engine/src/plugins/host/worker/pointer.rs) per worker generation. No coordinates, window handles or invented MIDI events cross that boundary.

The [host](../../engine/src/plugins/host/mod.rs) requires an approved, open instrument on a healthy current chain. The [session](../../engine/src/session/plugin_editor.rs) checks transport and device eligibility. Only a fresh press can acquire output. A captured hold renews at most every 250 ms for up to 30 seconds. Losing capture or closing the view ends renewal. A sample rate mismatch fails preparation without retiring the instrument.

The [callback's frame budget](../../engine/src/audio/drain.rs) covers path latency plus the larger of two seconds and the existing capped host tail. Requests extend the budget without adding durations together. The callback acknowledges requests on the current plan before idle release. The [stopped clock](../../engine/src/audio/graph/hosted.rs) holds project time. The [graph](../../engine/src/audio/graph/schedule.rs) retains enabled main and auxiliary routes, mute, solo and master processing. See also [foreground output closing before live notes finished](47e980c7-58cb-446f-9425-ca4afacd4aa0-foreground-output-tail.md).

## Verification and limits

Isolated Rust metadata tests covered a quick tap, captured hold, release, lost capture, timeout, path latency, tail overlap and idle release in the pointer, drain and report code. The Windows observer passed a metadata-only type check. The additional checks `editor_preview_requires_an_approved_current_instrument` and `editor_preview_holds_the_project_clock_across_delayed_stages` in the [host](../../engine/src/plugins/host/tests.rs) and [clock](../../engine/src/audio/graph/hosted.rs) tests passed in the integrated workspace.

No real window messages, device, plug-in, processing block or audio output were exercised. A vendor window on another thread or an editor that handles input outside this mouse path may need separate investigation. A working host keyboard alone cannot confirm internal audition support or rule out a different output bus.

## Instrument presses in a texture view

[Forwarded child messages](../../engine/src/plugins/host/worker/relay.rs) bypass the native mouse hook. Sharing a pressed flag across both input sources also let a cancellation from one source end the other source's activity. The [worker observer](../../engine/src/plugins/host/worker/mouse.rs) tracks native and forwarded presses separately. Only the current instrument frame can issue the bounded activity signal. A cancelled drag releases the forwarded hold.

The [dispatch tests](../../engine/src/plugins/host/worker/input_policy/tests.rs) use simulated child windows and the [pointer clock](../../engine/src/plugins/host/worker/pointer.rs). This checks the signal and its lifetime. It cannot establish audible behavior.
