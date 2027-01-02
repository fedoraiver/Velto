# A folded dialog kept a blank strip below its title bar

English | [中文](9f80e5f0-e43c-4b77-945f-e123274ba93e-folded-modal-height.zh.md)

## Symptom and cause

Folding **Close project?** hid the form but left a dark strip under the title. Clicking that strip did nothing. The dialog still owned the space, so its backdrop never received the click that would cancel the prompt.

After [`modal_title`](../../ui/src/widgets/modal.rs) allocated the title row, egui's layout cursor was already below the row and its trailing gap. Calling `set_min_height` from there reserved the title height a second time, even when the body had fully collapsed. The animation also estimated the body height using window margins, although the dialog uses a popup frame.

## Fix

Subtract `frame.outer_rect(row).height()` from the expanded dialog height to measure the body, including the gap. During folding, extend the layout to `row.bottom() + body_height * openness`. At zero openness the layout ends at the row's bottom. The [title fill](../../ui/src/widgets.rs) covers the popup's inner margins and only the border extends beyond it.

The title still handles dragging, folding and closing. The modal backdrop still blocks the workspace. A backdrop click cancels the [close prompt](../../ui/src/titlebar/close.rs). [Workspace recovery](../../ui/src/draft_recovery.rs) ignores that click so it cannot dismiss the offer or restore a draft.

## Verification

Static review found the same title helper in both dialogs and in [preference resets](../../ui/src/preferences/navigation/reset.rs), [track groups](../../ui/src/arrangement/track_groups.rs), [routing](../../ui/src/panels/routing.rs), [plug-in placement](../../ui/src/plugins/placement.rs) and [score dialogs](../../ui/src/score/exchange.rs). Each skips its body when the helper returns false.

The [Chinese close prompt test](../../ui/src/titlebar/close/tests.rs) compares the dialog bounds with the painted title plus its border. It clicks eight points below the fill and checks that the prompt closes, no request is sent and the project stays marked as unsaved.

The [recovery tests](../../ui/src/draft_recovery/tests.rs) check the fill, hit area, modal layer, dragging and expansion with animations on and off. A separate case checks that clicking × closes the viewport without resolving the recovery offer. All three focused tests passed on Windows with simulated egui input. These checks did not use a live desktop.

Related problems include [title colors on inactive windows](eec6b4da-b7ce-49d4-aa52-4269a417b17c-window-title-fill.md) and [excess width after folding](1e6cc819-1071-404e-b71d-a2d2d06acc83-folded-wrapper-width.md).
