# An egui input test aborts after its assertions

English | [中文](d5ed8b76-f915-46fb-bac9-c7a95e116eb4-headless-texture-delta.zh.md)

## Symptoms and reproduction

A headless frame may produce valid geometry and still fail on disposal. The same failure recurred in piano, mouse and timecode tests.

## Cause and fix

A headless test owns the nonempty `TexturesDelta` normally consumed by the rendering backend. Clear unused texture changes immediately after receiving a frame, then inspect retained output. Otherwise an assertion can unwind through a second panic.

## Repeated failures in module tests

Clear `output.textures_delta` in the helper that calls `run_ui`, including frames used only to locate a control. Keep the shapes, pointer responses and emitted commands for the assertions. A click test can fail while dropping its initial layout frame, before it sends a click.

- **MIDI controls.** Four Windows tests in `ui/src/devices/console/tests.rs` and `ui/src/midi_chain/tests.rs` failed on frame disposal. After `ebbe789b`, all four passed by exact name. The separate command schema failure occurred outside these fixtures.
- **Session View and score.** Seven Windows tests failed across `ui/src/layout/session_view.rs`, `ui/src/session_view/tests.rs` and `ui/src/score/tests.rs`. Clearing the unused updates at four sites in `da5037b1` kept the original selection, layout and modal input checks intact. All 15 UI cases passed on the second run.
- **Transient review and plug-ins.** The reverse-direction warning test in `ui/src/arrangement/transients/tests.rs` failed on macOS. After `85003375`, all nine selected UI tests passed. The chain preset fixture in `ui/src/plugins/chain_presets/tests.rs` was corrected in `3c2d7e72` before its first run. Both tests passed. The Windows trust panel test in `ui/src/preferences/plugin_trust.rs` also passed after clearing its frame.
- **Track versions.** At `201415de`, the header test dropped one unapplied update and only 15 of 16 cases passed on macOS. In `b1d9ecfe`, the frame helper in `ui/src/arrangement/track_versions/tests.rs` clears updates before reading shapes. After a separate test ownership fix in `ed63ba0c`, all 19 cases passed, including the header click, stale release and note selection checks.
- **Preventive changes.** The track group and stem separation helpers cleared their unused updates before their first runs in `be468a5b` and `d7ee7003`. Both suites passed their headless checks. The initial build failures involved egui temporary data requiring `Default`. Neither suite observed a texture disposal failure.

## Checks and limits

The corrected simulated input and timecode cases passed. Check that the intended named cases actually ran and that subsequent frames complete. This only tests fixture ownership, not GPU uploads.

Source · [piano.rs](../../ui/src/keyboard/tests/piano.rs) · `07435dc` · `9cfbab0` · `8a9ed1c`

Related cases · [The timecode border fills a tall Transport panel](fbb47d36-171f-4e42-8c67-fe41c611dee2-timecode-stretched-frame.md)

The same assertion interrupted all five collaboration panel tests. After disposing each frame's texture delta, the five tests passed in the 159-case headless run. See [the panel tests](../../ui/src/collaboration.rs).

The [Finder reopen test](../../ui/src/start_page/finder.rs) also failed when dropping the frame after checking the restore and focus commands. Clearing the texture delta before reading the viewport output fixed the failure. All 13 selected startup and Finder tests passed without a native window. Actual Finder delivery and foreground activation remain unverified.

## Folder picker frames

The [grant field test](../../ui/src/workbench/project_open.rs) also dropped a nonempty texture delta after drawing its first simulated frame. It now clears that delta. `macos_grants_preserve_spaces_and_reject_multiline_picker_results` passed without a native picker.

## RT21 mix snapshot menu

All three [mixer toolbar tests](../../ui/src/panels/mixer/mix_snapshots/tests.rs) initially failed when the first simulated frame was dropped with one unapplied texture update. The headless harness has no renderer to consume it. In `644f23b9`, `Harness::frame` clears `output.textures_delta` after each `run_ui` call and retains the shapes and command for the pointer checks.

After rebuilding, we listed the three `mix_snapshots` cases and ran each by exact name. All three passed. The clicks covered saving selected tracks, comparing snapshots with the same name before an explicit recall, cancelling deletion when the revision changed and blocking recall after a track ID was reused. Native windows and GPU uploads remain unverified.

## Headless frames in the combined desktop

The same disposal assertion affected the MIDI controls, [Session View](../../ui/src/session_view/tests.rs), [score](../../ui/src/score/tests.rs), [trust panel](../../ui/src/preferences/plugin_trust.rs), [track versions](../../ui/src/arrangement/track_versions/tests.rs), [level meters](../../ui/src/panels/mixer/levels.rs) and [note expression menu](../../ui/src/curves/tests.rs). Clear the frame’s texture delta as soon as the headless harness receives it, before inspecting shapes or handling the next input. The [preset](../../ui/src/plugins/chain_presets/tests.rs) and separation harnesses received the same correction during inspection, before running the affected frames.

The track version case passed after `b1d9ecfe`. The Windows meter selection went from eight of nine to nine of nine after `83d26417`, and note expression from 21 of 22 to 22 of 22 after `42ab31db`. At `7816104a` the Windows desktop and engine selection passed all 160 checks. The meter and version cases belonged to separate runs. These checks cover headless input and disposal. Native rendering and GPU texture uploads remain unverified.
