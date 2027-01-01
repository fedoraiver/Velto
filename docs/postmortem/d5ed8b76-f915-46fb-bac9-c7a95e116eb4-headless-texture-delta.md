# An egui input test aborts after its assertions

English | [中文](d5ed8b76-f915-46fb-bac9-c7a95e116eb4-headless-texture-delta.zh.md)

## Symptoms and reproduction

A headless frame may produce valid geometry and still fail on disposal. The same failure recurred in piano, mouse and timecode tests.

## Cause and fix

A headless test owns the nonempty `TexturesDelta` normally consumed by the rendering backend. Clear unused texture changes immediately after receiving a frame, then inspect retained output. Otherwise an assertion can unwind through a second panic.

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
