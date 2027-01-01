//! Reserve events for a presented editor until the final layout can validate them.
use super::*;

pub(super) fn press_position(events: &[Event]) -> Option<Pos2> {
    events.iter().find_map(|e| match e {
        Event::PointerButton {
            pos,
            pressed: true,
            button: PointerButton::Primary | PointerButton::Secondary | PointerButton::Middle,
            ..
        } => Some(*pos),
        _ => None,
    })
}

pub(super) fn lock_navigation(r: &Response) {
    // egui installs a filter only if the same widget already had focus at
    // the start of the pass. Arm it before the next batch can contain Tab.
    if r.gained_focus() {
        r.ctx
            .request_discard("Give the embedded editor keyboard navigation");
    } else {
        r.ctx.memory_mut(|m| {
            m.set_focus_lock_filter(
                r.id,
                egui::EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: true,
                },
            );
        });
    }
}

impl Pass {
    pub(super) fn collect(r: &Response, rect: Rect, gesture: &mut Gesture) -> Option<Self> {
        let ctx = &r.ctx;
        let (cancel, press, pointer) = ctx.input(|i| {
            let cancel = !i.focused
                || i.events.iter().any(|event| {
                    matches!(
                        event,
                        Event::WindowFocused(false)
                            | Event::Touch {
                                phase: egui::TouchPhase::Cancel,
                                ..
                            }
                    )
                });
            (cancel, press_position(&i.events), i.pointer.hover_pos())
        });
        if cancel
            || !r.enabled()
            || ctx.dragging_something_else(r.id)
            || egui::DragAndDrop::has_any_payload(ctx)
        {
            return None;
        }
        // contains_pointer describes the end of the batch. A quick drag can
        // start and end on different controls before egui runs even once.
        let hit = ctx
            .layer_transform_to_global(r.layer_id)
            .unwrap_or_default()
            * r.interact_rect;
        let inside = |p| hit.contains(p) && ctx.layer_id_at(p) == Some(r.layer_id);
        let hover = r.contains_pointer() && pointer.is_some_and(inside);
        let pressed = press.is_some_and(|p| inside(p) && (Some(p) != pointer || hover));
        if pressed && !r.has_focus() {
            r.request_focus();
        } else if press.is_some() && !pressed && gesture.buttons == 0 {
            r.surrender_focus();
        }
        let focus = r.has_focus() && (gesture.focused || pressed);
        let mut events = Vec::new();
        let mut budget = CAPACITY;
        let mut overflow = false;
        let mut collect = |event: &Event| {
            // High-rate motion must leave room for the release. Preserve
            // every boundary between moves, buttons, keys and wheel events.
            if let (Event::PointerMoved(pos), Some(Event::PointerMoved(last))) =
                (event, events.last_mut())
            {
                *last = *pos;
                return;
            }
            let count = match event {
                Event::Text(s) | Event::Ime(egui::ImeEvent::Commit(s)) => {
                    s.encode_utf16().take(CAPACITY + 1).count().max(1)
                }
                Event::MouseWheel { delta, .. } if delta.x != 0. && delta.y != 0. => 2,
                _ => 1,
            };
            if count > budget {
                overflow = true;
                return;
            }
            budget -= count;
            events.push(event.clone());
        };
        let (modifiers, time) = ctx.input_mut(|input| {
            let mut wheel = false;
            let mut keyboard = focus && gesture.focused;
            if focus {
                // egui-winit replaces some key presses with clipboard events.
                // Only restore the stroke. Never copy paste contents to the stream.
                gesture.clipboard.translate(input, "native-client", true);
            }
            input.events.retain(|event| {
                match event {
                    Event::PointerMoved(_) | Event::PointerButton { .. } | Event::PointerGone => {
                        if hover || pressed || gesture.buttons != 0 || gesture.hover {
                            collect(event);
                        }
                        if pressed && matches!(event, Event::PointerButton { pressed: true, .. }) {
                            keyboard = focus;
                        }
                        return true;
                    }
                    Event::MouseWheel { .. } if hover => wheel = true,
                    Event::ModifiersChanged(_) if keyboard => {
                        collect(event);
                        return true;
                    }
                    Event::Text(_) | Event::Key { .. } | Event::Ime(egui::ImeEvent::Commit(_))
                        if keyboard => {}
                    _ => return true,
                }
                collect(event);
                false
            });
            if wheel {
                input.smooth_scroll_delta = Vec2::ZERO;
            }
            (input.modifiers, input.time)
        });
        (!overflow).then_some(Self {
            layer: r.layer_id,
            rect,
            id: r.id,
            hover,
            events,
            pointer,
            modifiers,
            time,
        })
    }
}
