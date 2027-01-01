# Keep the track menu available outside real rows

English | [中文](da469c80-111d-40b3-b156-10d38e256528-blank-track-list-menu.zh.md)

## Regression and fix

After zooming past Fit, right-clicking the blank track list above or below the rows did nothing. [Timeline input](../../ui/src/arrangement/timeline.rs) applied the edit hit test to menu presses, so the existing `Hit::None` menu never received the click. The extra menu zone now covers the unused header column below the count, even with zero tracks. [Arrangement](../../ui/src/arrangement.rs) keeps the note selection while this menu is open. The menu needs no placeholder track or beat.

## Verification

The seven [empty track menu tests](../../ui/src/arrangement/tests/empty_track_menu.rs) simulate both margins, zero tracks, dismissal, stale presses and remapped clicks. Only choosing **Add track** issues a single `edit_track` at the current revision. The ruler, occupied headers, grid margins, scrollbars and piano roll retain their own rules. All seven simulations passed. Physical pointer input was not exercised.
