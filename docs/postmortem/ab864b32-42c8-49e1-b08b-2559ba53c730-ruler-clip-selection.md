# The ruler advertised clip deselection with only a loop range

English | [中文](ab864b32-42c8-49e1-b08b-2559ba53c730-ruler-clip-selection.zh.md)

## Symptom and cause

After a ruler drag, the menu could show a disabled **Deselect clip** with mouse and keyboard shortcuts. A double-click left the blue band in place. The band across the ruler and the vertical lines through the tracks come from [the transport loop bounds](../../ui/src/arrangement/timeline.rs). A [marquee](../../ui/src/arrangement/marquee.rs) covers only its lanes. A [focused clip](../../ui/src/arrangement.rs) has an outline on the selected track.

The menu checked for a clip ID or a marquee. The mouse resolver could still reserve the first click for deselection with neither present. It cached the hint on right-click, so a selection change from another client could leave the hint out of date. The [engine](../../engine/src/session.rs) resolves an incoming placement UID to a track-local clip ID. The desktop must check that ID against the current track and project.

## Fix and requirement clarification

[Arrangement selection](../../ui/src/arrangement/common_edits.rs) now requires a matching track and clip or a valid marquee from the current revision. The menu, [mouse resolution and hints](../../ui/src/mouse.rs) and [keyboard availability](../../ui/src/extensions.rs) use this decision. The desktop clears a marquee locally. For a focused clip, it also sends one `select` that retains the track. With neither present, deselection stays disabled and leaves the gesture available for another binding or seeking.

**Requirement clarification.** Keeping the loop intact during `velto.deselect` is intentional. When only loop bounds are set, the menu explains the disabled item. The separate [Reset loop range action](../../ui/src/actions.rs) sends `set_transport` with both bounds zero and preserves the loop switch. At that stage it had no factory shortcut.

## Verification and limits

Static checks confirmed separate command paths and unchanged factory bindings. Targeted formatting and whitespace checks passed. The [in-memory ruler tests](../../ui/src/arrangement/tests/mouse_bindings/ruler.rs) cover the section strip, loop-only state, independent rebinding, a simulated status change while the menu is open and cross-track selection. The egui tests passed after integration. Live clients and native pointer input remain unverified.

## Revised ruler and selection defaults

**Requirement change.** In the [factory map](../../assets/mouse.json) and all eight bundled presets, a double left click on the loop band resets the range. Clicking either ruler row seeks on release. The [ruler tests](../../ui/src/arrangement/tests/mouse_bindings/ruler.rs) verified both gestures and custom bindings. See also [playhead drags at beat zero](4b4075d6-b513-4e43-b837-ee6926ee435b-playhead-divider-capture.md).

When the ruler also handled double-click reset, a single click waited for the double-click interval. A drag that snapped back to its start could fall through to a seek. The [ruler handler](../../ui/src/arrangement/timeline/ruler.rs) now separates the section and bar rows from a 12-point band below them. With the defaults, every click on either row sends `seek` in the release frame. A drag with no snapped span sends nothing. The band handles send only the changed bound. Moving the middle preserves the duration. A clipped edge has no handle, and the first grip at beat zero stays clear of the track header divider.

The [preset upgrade](../../protocol/src/keyboard/presets/gestures.rs) checks the whole old factory row and any recorded override. The [engine](../../engine/src/settings.rs) also checks the saved mouse snapshot. In five temporary settings round trips without snapshots, only the untouched default moved to the band. A different button, a different condition, a deleted row and an empty list survived restart. [Preset tests](../../protocol/src/mouse/tests.rs) checked reset, removal and restoration in all nine factory maps.

On Windows x64, all 16 ruler simulations passed with the integrated playhead and marquee handlers. They covered repeated clicks while stopped and playing, narrow and clipped ranges, cancellation and stale releases. With playback stopped, the CLI sent seeks and range changes to an [isolated engine](../../tools/isolated_session.py). MCP reads matched all 20 expected states with looping enabled and disabled. The selected clip, project bytes, revision and undo availability stayed unchanged. The playing cases used simulated status. Device timing and native pointer input remain unverified.

**Selection change.** Extending marquee starts to every grid margin exposed a coordinate error. Converting a negative row to an unsigned index could select the first track. The [blank-space handler](../../ui/src/arrangement/timeline/blank.rs) checks the vertical bounds before conversion and resolves the beat separately. The [marquee](../../ui/src/arrangement/marquee.rs) uses the same unsnapped rectangle for preview and hit testing, counting only real track rows when automation lanes are open.

A click can require both `select` and `seek`. The panel returns one command per frame, so the seek expires after the next frame. New input, focus loss or a context change cancels it. All ten [empty-grid tests](../../ui/src/arrangement/tests/empty_marquee.rs) passed, including drags from all four sides and corners, zero tracks, spans shorter than one grid step and cancellation of a pending seek. Physical input remains unverified.
