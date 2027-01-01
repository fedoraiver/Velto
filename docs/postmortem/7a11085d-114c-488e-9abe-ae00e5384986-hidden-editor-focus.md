# Refocusing a hidden editor leaves it invisible

English | [中文](7a11085d-114c-488e-9abe-ae00e5384986-hidden-editor-focus.zh.md)

## Symptoms and reproduction

Open a native editor, switch the Wrapper to Parameters or select another docked tab, then double-click the original device again. The host could report an open editor while the user still saw no native window. A popup covering the target just before focus could reproduce the same race.

## Cause and fix

The [launch queue](../../ui/src/plugin_launch.rs) sent focus based on `editor_open` alone. Only the [Wrapper](../../ui/src/wrapper.rs) tracks the active tab and checks whether the current frame has a visible target.

In `67cdf4f`, the queue hands an existing editor to `Wrapper::focus` after checking the current host generation. Reactivate the original tab, keep its title and leave Parameters mode. Request visible placement or restore the separate window after a placement failure. A placement acknowledgement alone cannot authorize focus. Wait for a subsequent status to confirm placement, then compare the applied revision and surface with the current target again. If a popup now obscures the editor, wait for visibility to return. Send `control_plugin_editor` with action `focus` once. Dismissing the Wrapper cancels the outstanding launch.

## Checks and limits

- [Launch simulations](../../ui/src/plugin_launch/tests.rs) cover a single handoff and cancellation in `double_click_hands_focus_to_the_wrapper_once_with_auto_start_off` and `wrapper_dismissal_cancels_a_late_focus_before_it_can_raise_the_tab`.
- [Wrapper simulations](../../ui/src/wrapper/tests.rs) check repeated gestures, temporary occlusion and title retention in `focus_waits_for_a_visible_confirmed_surface_and_keeps_the_original_title`. `reactivation_selects_the_original_docked_tab` checks the selected tab.

Static inspection confirmed that `View::can_focus` checks the current target before dispatch. The simulations were not run for this record. Windows foreground activation and keyboard focus inside real plug-ins remain unverified.

Related cases · [A failed close or detach leaves an editor without its Wrapper tab](4c5ced6d-881a-4a73-a9ea-7ebe7bfd1729-wrapper-dismissal.md) · [Native editors cannot follow independent Wrapper zoom](8148f051-07ed-4212-a1a9-1b42e6683647-native-wrapper-zoom.md)
