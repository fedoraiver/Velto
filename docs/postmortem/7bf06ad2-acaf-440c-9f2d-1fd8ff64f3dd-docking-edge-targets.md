# Docking a panel across the whole workspace

English | [中文](7bf06ad2-acaf-440c-9f2d-1fd8ff64f3dd-docking-edge-targets.zh.md)

## Symptoms and cause

With two groups side by side, drag a tab to the top of one group to make a row above both. The old drop handler could insert the tab or split that group. Moving farther up onto the main window’s top bar left no target. The handler searched only group rectangles and anchored each move to a panel in the group. A full-width row requires a split at the root of the [workspace tree](../../ui/src/layout.rs).

**New requirement.** Show the proposed layout before release, including when hovering over a window docking command. This introduces a risk. If hit testing uses the rectangles just drawn, a tab sliding away from a stationary pointer can change the insertion slot again.

## Keep the target stable

1. In [`hit`](../../ui/src/layout/preview.rs), check the entire top and bottom bars first, including the corners. Then check the side strips, which widen at the arrows. These targets use `Op::Move` with no anchor. Only then look for a tab slot, merge or split within a group. A small margin keeps a slight reversal near a bar or tab midpoint from immediately switching targets.
2. Capture the source workspace and its drop zones when preview starts. Resolve the pointer against those zones and apply each proposed move to a fresh copy of the source. Count [tab slots after removing the dragged tab](09150808-cbe5-489b-9336-c74efafe7155-tab-insertion-index.md). Use the currently visible rectangles to start the next animation. Identify tabs by panel ID so a new split cannot change the dragged tab’s identity.
3. In the [main window](../../ui/src/main.rs), disable panel input during preview and isolate changes to desktop preferences in a temporary copy. Keep a detached window open while its panel previews in the main window. Apply the move once on a valid release or menu click. Cancelling the drag or dismissing the menu discards the preview.

## Checks and limits

Source review confirmed that `Interaction::target` reads the captured zones while `Motion::new` receives the latest visible zones. The [geometry tests](../../ui/src/layout/preview.rs) check bar priority, small reversals and animation changes. The [simulated input tests](../../ui/src/layout/preview_tests.rs) compare the preview with the committed layout, count operations and check that Esc or focus loss prevents a later release from committing. They also cover all four menu directions and redocking with an already translated pointer position.

This review did not run the tests or verify native window dragging, coordinate conversion across displays or animation on a desktop.
