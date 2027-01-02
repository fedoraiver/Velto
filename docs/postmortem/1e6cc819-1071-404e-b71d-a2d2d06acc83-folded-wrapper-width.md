# A folded plug-in window kept its full width

English | [中文](1e6cc819-1071-404e-b71d-a2d2d06acc83-folded-wrapper-width.zh.md)

## Symptom and cause

Clicking the triangle on a wide floating wrapper such as **Ample Guitar M · Track 6** hid the editor. The title still spanned the original width. Even the blank space between the name and the zoom menu blocked clicks on windows underneath.

The [floating frame](../../ui/src/wrapper/frame.rs) used a custom title and interpolated only the height. It passed the full width to egui, so the window still owned that entire strip. Hiding the menus alone would have left the same input area.

## Change to the controls

The previous tests expected zoom and **Layout** to remain available while folded. The revised requirement follows Settings. A folded floating wrapper shows only the triangle, title and close button. Docked groups keep their tab controls.

## Fix

The [title bar](../../ui/src/wrapper/frame/chrome.rs) measures one line in the current Heading font. It reserves both buttons, their gaps, the frame margins and enough space to drag a short title. The folded size cannot exceed the fitted window. Long names truncate between the buttons.

Both dimensions follow the fold animation, or change immediately when animations are off. Dragging the folded window updates the saved origin. Keeping the [measured editor size](849dd341-9616-4ee2-840d-37d14e6305a9-wrapper-client-size.md) separate lets expansion restore the same view and controls. [Title button feedback and cancellation](2c1cda1f-b60d-4eea-a29b-d290e3960c2b-window-title-button-hover.md) remain separate from dragging.

## Verification

The [fold tests](../../ui/src/wrapper/frame/tests/fold.rs) place another window's triangle under the old title strip and click it after folding. They also cover changes to the title and font, narrow workspaces, closing, animation and restoration after dragging. Source review, targeted formatting and whitespace checks passed. The simulations and a live plug-in window remain unverified in this worktree.
