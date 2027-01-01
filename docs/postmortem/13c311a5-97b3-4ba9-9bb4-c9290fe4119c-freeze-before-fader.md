# Printing the post-fader mix would apply track gain twice

English | [中文](13c311a5-97b3-4ba9-9bb4-c9290fe4119c-freeze-before-fader.zh.md)

## Trigger and cause

A [hosted freeze](../hosted-freeze.md) keeps the track's mix controls active. Taking the ordinary export output would print gain and pan into the file and apply them again on playback. The master clamp would also remove floating-point headroom before the track fader could attenuate the signal. Neutralizing automation in the snapshot could change a linked parameter or a sidechain.

## Correction

[Isolate the target](../../engine/src/media.rs) with its required key inputs. After attaching the offline plan, the [WAV worker](../../engine/src/audio/wav.rs) asks the [graph](../../engine/src/audio/graph.rs) to select exactly one main output. Only that edge reads the post-insert, pre-fader buffer. The freeze skips master gain, click and limiting. Sidechain taps and automation values keep their original meaning. The ordinary export path keeps its master stage.

## Verification and limits

Static inspection traced the edge selection through `Graph::prepare_freeze`, `Channel::route`, `Master::render` and the [32-bit float writer](../../engine/src/audio/export_format.rs). The [routing fixture](../../engine/src/exports/freeze_tests.rs) covers a non-first target, linked controls and an upstream key. This check compiled the graph test `hosted_freeze_taps_only_the_isolated_output_before_mix_and_limiting` without running it. It did not measure the signal, headroom, dynamic latency or audible tail.

The routing fixture passed on macOS arm64 using only project metadata. The test did not render a file.

Related case · [An enabled plug-in prevented a freeze from committing](c2e0d433-27bd-4349-a9a8-f6bf9af28c3b-hosted-freeze-bypass.md)

## Limiting after level capture

Static review of `d1f6d29f` found that moving the clamp after [level capture](../../engine/src/audio/graph/levels.rs) had moved it outside the freeze guard in `Master::render`. A frozen sample of 1.25 would reach the float writer as 1.0. Turning down the track on playback could no longer recover the difference.

At `9c81c224`, [`Graph::finish_output`](../../engine/src/audio/graph.rs) captures levels before limiting and skips the clamp for a freeze. Ordinary preview and export still clamp both channels. The bus outputs still read the post-fader buffers before this step.

`hosted_freeze_taps_only_the_isolated_output_before_mix_and_limiting` now checks positive and negative peaks on both paths. [`levels_first_overload_survives_control_and_callback_priming`](../../engine/src/audio/graph/levels/tests.rs) checks that the meter retains 1.25 while the output reaches 1.0. The macOS integration checks cover compilation and test discovery only for these two cases. Signal processing and the contents of a rendered freeze remain unverified.
