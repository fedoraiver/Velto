# Keep mute and solo colors on the buttons

English | [中文](35b5535b-816b-478c-bd29-67ed53f91b68-mute-solo-button-highlights.zh.md)

## Requirement change

The original design colored the entire header and timeline row when the user muted a track such as Soft Hats. The revised design reserves red and yellow, or the two custom theme colors, for the active M and S buttons.

## Implementation

[Arrangement](../../ui/src/arrangement.rs) and its [headers](../../ui/src/arrangement/headers.rs) used the switch state to paint two backgrounds and select an outline color. Both now use the ordinary surfaces and an independent selection outline. The [shared button painter](../../ui/src/theme/mute_solo.rs) still highlights active buttons in Arrangement and Mixer. Audibility still dims excluded clips.

## Verification

The [simulated row check](../../ui/src/arrangement/tests/mute_solo.rs) failed with the old tint. All 28 targeted silent interface tests passed after the change, covering the buttons, stripe, grid, selection, dimming, stale clicks and track reordering. No native display or audio checks ran.
