# Floating window title buttons showed no hover feedback

English | [中文](2c1cda1f-b60d-4eea-a29b-d290e3960c2b-window-title-button-hover.zh.md)

## Symptom and cause

In [Messages](../../ui/src/notifications.rs), moving the pointer over the collapse arrow or close button left both icons looking idle. The buttons still responded to clicks. The [theme](../../ui/src/theme/style.rs) sets distinct hover and pressed backgrounds, keeps the same foreground when it remains legible and sets expansion to zero. In [egui 0.36.2](../../ui/Cargo.toml), `paint_default_icon` draws a triangle and `close_button` draws two lines. Neither paints the background.

## Fix

The [title button painter](../../ui/src/theme/window_title.rs) uses the hovered button's response on the topmost layer. It adds a background behind the existing icon in the same paint list, preserving the triangle's rotation and leaving focus, clicks and title dragging to egui. The arrow follows the theme's hover and pressed colors. The cross shares the [red close colors](../../ui/src/theme/hover.rs) used by [Settings and detached panels](../../ui/src/detached/window.rs).

When upgrading egui, check that the button rectangles still meet the edges of `__title_click` and that the icon shapes still match. The [window cursor logic](dcbf05c3-4fbf-485b-84b4-77e838603809-egui-window-cursors.md) also relies on that title response.

## Verification

Source inspection found seven native close buttons, three with a collapse arrow, and two callers using Velto's own close control. Targeted formatting and whitespace checks passed. The [window_title_buttons tests](../../ui/src/theme/hover_tests.rs) exercise entering and leaving each button, hover without activation, single clicks, dragging, keyboard focus, focus loss, disabled controls and popup occlusion. Both in-memory tests passed after integration. Native display scaling and visual appearance remain unverified.

## Requirement change for folding and close targets

The Messages close button highlighted only the area around the icon. Settings used a padded button but had no fold triangle. Recoloring the icon could not unify their hit areas. [The shared title](../../ui/src/detached/window.rs) now gives ordinary windows the Settings close slot and egui's collapse control. It leaves egui's separate close target unset. A release outside the button or under a covering window cancels a pointer click. A missing body while collapsed is a valid open state. Persist the expanded size and any title movement separately.

[Modal titles](../../ui/src/widgets/modal.rs) keep their blocking backdrop and skip the body. [Loading windows](../../ui/src/wrapper/loading.rs) retain their request. [Wrapper frames](../../ui/src/wrapper/frame.rs) fold by instance, preserve zoom and splitter sizes and withdraw hidden input targets. Explicit focus reveals the requested instance. Refreshing its name leaves its state alone.

`window_title_buttons` compares slot geometry, hover, cancellation and dragging across simulated scales. `wrapper_fold_` checks floating and docked instances, including animation and tab changes. For moving controls, sample the final hit map after the measurement pass. The recovery and loading tests check that a fold cannot confirm, cancel or repeat a pending operation. One additional close test found that `ui.close()` marked the modal area while the inner frame still reported `should_close()` as false. [Recovery](../../ui/src/draft_recovery.rs) checks `will_parent_close()` so × follows Cancel without confirming an offer. All five title button, six wrapper fold and nine recovery cases passed. No system title bar or third-party editor was exercised.
