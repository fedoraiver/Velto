# The ruler advertised clip deselection with only a loop range

English | [中文](ab864b32-42c8-49e1-b08b-2559ba53c730-ruler-clip-selection.zh.md)

## Symptom and cause

After a ruler drag, the menu could show a disabled **Deselect clip** with mouse and keyboard shortcuts. A double-click left the blue band in place. The band across the ruler and the vertical lines through the tracks come from [the transport loop bounds](../../ui/src/arrangement/timeline.rs). A [marquee](../../ui/src/arrangement/marquee.rs) covers only its lanes. A [focused clip](../../ui/src/arrangement.rs) has an outline on the selected track.

The menu checked for a clip ID or a marquee. The mouse resolver could still reserve the first click for deselection with neither present. It cached the hint on right-click, so a selection change from another client could leave the hint out of date. The [engine](../../engine/src/session.rs) resolves an incoming placement UID to a track-local clip ID. The desktop must check that ID against the current track and project.

## Fix and requirement clarification

[Arrangement selection](../../ui/src/arrangement/common_edits.rs) now requires a matching track and clip or a valid marquee from the current revision. The menu, [mouse resolution and hints](../../ui/src/mouse.rs) and [keyboard availability](../../ui/src/extensions.rs) use this decision. A local marquee clears locally. A focused clip also sends one `select` retaining its track. With neither present, deselection stays disabled and leaves the gesture available for another binding or seeking.

**Requirement clarification.** Keeping the loop intact during `velto.deselect` is intentional. When only loop bounds are set, the menu explains the disabled item. The separate [Reset loop range action](../../ui/src/actions.rs) sends `set_transport` with both bounds zero and preserves the loop switch. It has no factory shortcut.

## Verification and limits

Static checks confirmed separate command paths and unchanged factory bindings. Targeted formatting and whitespace checks passed. The [in-memory ruler tests](../../ui/src/arrangement/tests/mouse_bindings/ruler.rs) cover the section strip, loop-only state, independent rebinding, a simulated status change while the menu is open and cross-track selection. The egui tests passed after integration. Live clients and native pointer input remain unverified.

## Revised ruler and selection defaults

The factory map and the eight bundled presets now bind a double left click on the Arrangement ruler to `velto.reset_loop_range`. It keeps looping enabled or disabled as before and preserves the clip selection. Deselect clips remains available from the menu and can be rebound. The FL Studio preset keeps the piano roll deselect shortcut. [Ruler simulations](../../ui/src/arrangement/tests/mouse_bindings/ruler.rs) passed with the effective bindings.

A separate selection requirement allows a drag from below the last track. The [marquee](../../ui/src/arrangement/marquee.rs) uses continuous pointer beats in both directions. It intersects the rectangle with the actual lanes before enumerating clips. [Empty-grid tests](../../ui/src/arrangement/tests/empty_marquee.rs) passed for zero tracks, cancellation and sub-grid spans. Other edits retain their snap settings.
