# Measuring hidden menus in the compact title bar

English | [中文](2f5146f1-5394-4992-b23b-bea1fa78a78c-compact-menu-measurement.zh.md)

## Why hidden labels still cost work

With the compact menu preference enabled, the project title bar showed a single Menu button. The [title bar](../../ui/src/titlebar.rs) still checked the extension registry for a Scripts menu and measured every expanded menu label before the layout code could discard the width.

## Decide when to measure

Pass the width calculation to [`Geometry::new`](../../ui/src/titlebar/geometry.rs) as a function. Forced compact mode skips that function and measures the Menu button. With automatic sizing, even a narrow window needs the expanded width to decide whether to collapse the menus. Opening [Menu](../../ui/src/workbench.rs) still checks which commands to show. Measure the Velto wordmark only when its preference is enabled.

## Verification and limits

The [title bar test](../../ui/src/titlebar/tests.rs) `compact_titlebar_skips_expanded_menu_measurements_until_needed` passed in serial and four-thread runs. It toggles forced compact mode and the presence of Scripts. The first two compact layouts made zero calls to the width function. The next two automatic layouts made one call each. Returning to compact mode left the total at two. The counter covers only calls to that function. Registry visits elsewhere, frame time and visible performance on a physical display remain unmeasured.

For a related case where hit testing must continue during reuse, see [Docking a panel across the whole workspace](7bf06ad2-acaf-440c-9f2d-1fd8ff64f3dd-docking-edge-targets.md).
