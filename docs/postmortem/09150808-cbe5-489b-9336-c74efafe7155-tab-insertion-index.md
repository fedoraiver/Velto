# Steps cannot be dropped before Mixer

English | [中文](09150808-cbe5-489b-9336-c74efafe7155-tab-insertion-index.zh.md)

## Symptoms and reproduction

Dropping the last tab at the start of its own strip either appended it or split the panel. Compare the insertion mark to the resulting order.

## Cause and fix

A center drop only appended to a group. Hit-test tab rectangles before content, compute the gap from their midpoints and adjust for removal of the source tab. Use another tab as the target anchor. A blank spot inside the window cannot request detachment.

## Checks and limits

`steps_drops_before_mixer_without_splitting_and_moves_right_by_one_slot` checked both directions. The layout tests also exercised cancellation, redocking and saved order through simulated input. The tests did not measure native drag feedback.

Source · [layout.rs](../../ui/src/layout.rs) · `ed70966`

Related cases · [Dragging a detached panel sends moves back to Windows](00f3b1b7-09ef-40a0-a2a3-b58a798a58ac-detached-geometry-echo.md)
