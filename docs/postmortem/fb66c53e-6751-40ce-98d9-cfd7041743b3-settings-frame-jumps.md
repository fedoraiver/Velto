# The Settings window moves or resizes when switching tabs

English | [中文](fb66c53e-6751-40ce-98d9-cfd7041743b3-settings-frame-jumps.zh.md)

## Symptoms and reproduction

Open a short page in Settings, drag the title bar, select a longer page and scroll. Compare the outer rectangle and the top navigation before and after each change.

## Cause and fix

A fixed center anchor kept reapplying the position. The selected page also affected the window size. In `Preferences`, center the initial rectangle once, constrain it to the available screen and let the user move it. Keep navigation outside the page scroll area and disable automatic shrinking on both axes.

## Checks and limits

`settings_pages_keep_the_navigation_and_dragged_frame_in_place` passed with simulated input across the pages. It checks the dragged frame and navigation. Native display scaling and monitor changes were not exercised.

Source · [preferences.rs](../../ui/src/preferences.rs) · `b269dff`

Related cases · [The timecode border fills a tall Transport panel](fbb47d36-171f-4e42-8c67-fe41c611dee2-timecode-stretched-frame.md)

## Follow-up for file dialogs and modal windows

The requirement now covers every Velto window. **Open project** and **Save current package** had the same fixed anchor. [File dialogs](../../ui/src/workbench.rs) center only their initial rectangle. [Modal titles](../../ui/src/widgets/modal.rs) provide a drag surface on the modal layer, keeping the backdrop active. A drag ending over a confirmation button must require a new click. Native file pickers and controls inside a vendor's editor remain under their own window systems.

The simulated input checks `open_project_title_drag_preserves_media_grants_and_corner_resize`, `save_current_package_title_drag_still_requires_a_separate_valid_click` and `modal_title_drag_keeps_the_backdrop_and_requires_a_new_restore_click` passed. The current [save dialog test](../../ui/src/workbench/project_open/window_drag.rs), `save_actions_title_drag_requires_separate_preview_and_confirmation_clicks`, checks separate clicks for preview and confirmation after dragging. Live window behavior remains unverified.

## Grouped navigation and returning to search results

**Requirement change.** Settings now groups pages under four headings. Switching from results to a detailed editor could shorten the list during the click and clamp its scroll offset. [Navigation](../../ui/src/preferences/navigation.rs) finishes drawing the list before opening the destination. The results and each page keep separate scroll positions. Search stays visible when a category picker replaces the sidebar.

[Simulated input](../../ui/src/preferences/navigation/tests.rs) passed at 1220 × 840 and 540 × 490 logical points, covering the fixed search field, return position, narrow picker and reset confirmation. A [separate test](../../ui/src/theme/hover_tests.rs) compared title buttons at 1, 1.25, 1.5 and 2 pixels per point. These checks do not cover moving a native window between monitors.
