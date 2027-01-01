# Retired playback plans keep unloaded media alive

English | [中文](1b1fb870-a7a0-4e58-a28c-12fcb090d1fd-retired-media-producers.zh.md)

## Symptom and cause

Start a long arrangement, pause, then unload the source while the output stays open. The source could still count against the [pool limits](../../engine/src/audio/media.rs). A producer waiting for an empty page held the last reference. It waited for the engine to drop the playback graph, but a [triple-buffer slot](../../engine/src/audio.rs) can hold a retired graph until a later edit. A rapid second publication can even replace a plan before the device sees it.

## Change

At a block boundary the device signals the outgoing producer before exchanging slots. Publication also signals the producer in the slot returned to the control thread, covering plans the device skipped. A missed deadline ends prefetch too. The [producer](../../engine/src/audio/media/stream.rs) wakes, observes the stop request and releases its source references. The callback never waits for thread termination. Export jobs keep their independent references.

## Verification

On Windows x64, the [replacement regression](../../engine/src/audio/media/tests.rs) initially found one remaining reference after unloading an unadopted plan. The test now passes both before and after device adoption, without another publication. It uses a simulated handoff and a producer reading only empty timeline pages. Real disk latency during cancellation and memory usage with live devices remain unmeasured.

Related case · [Bounded media plans](ba641170-64d3-41c7-9a96-c068b01e1fe2-bounded-media-plans.md)
