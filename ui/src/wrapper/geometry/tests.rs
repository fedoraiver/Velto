use super::*;
use egui::{Event, Id, Modifiers, PointerButton, Pos2, RawInput, pos2, vec2};

fn input() -> RawInput {
    RawInput {
        screen_rect: Some(Rect::from_min_max(pos2(0., 0.), pos2(640., 480.))),
        ..Default::default()
    }
}

fn pass(
    ctx: &Context,
    input: RawInput,
    mut draw: impl FnMut(&mut Geometry, &mut Ui),
) -> HashMap<String, EditorSurface> {
    let mut geometry = Geometry::default();
    let mut surfaces = HashMap::new();
    ctx.run_ui(input, |ui| {
        geometry.begin();
        draw(&mut geometry, ui);
        surfaces = geometry.finish(ctx);
    })
    .drop_without_applying_deltas();
    surfaces
}

fn slot() -> Rect {
    Rect::from_min_max(pos2(20., 40.), pos2(200., 160.))
}

fn floating(ctx: &Context, name: &str, rect: Rect, pinned: bool, draw: impl FnOnce(&mut Ui)) {
    let layer = LayerId::new(Order::Background, Id::new(name));
    if !pinned {
        ctx.set_sublayer(LayerId::background(), layer);
    }
    egui::Area::new(layer.id)
        .order(layer.order)
        .fixed_pos(rect.min)
        .default_size(rect.size())
        .fade_in(false)
        .show(ctx, |ui| {
            ui.set_min_size(rect.size());
            ui.painter().rect_filled(rect, 0., egui::Color32::GRAY);
            draw(ui);
        });
}

#[test]
fn client_pixels_ignore_monitor_origin_and_native_focus_transfer() {
    let ctx = Context::default();
    for (focused, origin) in [(true, pos2(100., 50.)), (false, pos2(-1800., -200.))] {
        let mut raw = input();
        raw.focused = focused;
        raw.events.push(Event::PointerGone);
        let viewport = raw.viewports.get_mut(&ViewportId::ROOT).unwrap();
        viewport.focused = Some(focused);
        viewport.native_pixels_per_point = Some(1.5);
        viewport.inner_rect = Some(Rect::from_min_size(origin, vec2(640., 480.)));
        let result = pass(&ctx, raw, |g, ui| {
            let rect = Rect::from_min_max(pos2(10.25, 20.75), pos2(110.75, 60.25));
            g.register(ui, "fx", rect, 1.25);
        });
        assert_eq!(
            result["fx"],
            EditorSurface {
                x: 16,
                y: 32,
                width: 150,
                height: 58,
                scroll_x: 0,
                scroll_y: 0,
                visible: true,
                scale: 1.25,
            }
        );
    }
}

#[test]
fn clips_to_both_the_ui_and_client_and_rejects_invalid_slots() {
    let result = pass(&Context::default(), input(), |g, ui| {
        ui.set_clip_rect(Rect::from_min_max(pos2(45., 60.), pos2(800., 250.)));
        g.register(ui, "partial", slot().with_max_x(720.), 1.);
        g.register(ui, "outside", slot().translate(vec2(0., 300.)), 1.);
        g.register(ui, "tiny", slot().with_max_x(45.5), 1.);
        g.register(ui, "invalid", slot().with_max_x(f32::NAN), 1.);
        g.register(ui, "bad-scale", slot(), f32::INFINITY);
    });
    let partial = result["partial"];
    assert_eq!(
        (partial.x, partial.y, partial.width, partial.height),
        (45, 60, 595, 100)
    );
    assert_eq!((partial.scroll_x, partial.scroll_y), (25, 20));
    for name in ["outside", "tiny", "invalid", "bad-scale"] {
        assert_eq!(result[name], HIDDEN);
    }
}

#[test]
fn late_narrow_floating_panel_blocks_only_the_intersected_instance() {
    let ctx = Context::default();
    let result = pass(&ctx, input(), |g, ui| {
        g.register(ui, "first", slot(), 1.);
        g.register(ui, "second", slot().translate(vec2(180., 0.)), 1.);
        let strip = Rect::from_min_max(pos2(76., 71.), pos2(200., 73.));
        floating(&ctx, "panel", strip, false, |_| {});
    });
    assert_eq!(result["first"], HIDDEN);
    assert!(result["second"].visible);
    // A retained hit-test area no longer paints over the editor.
    let draw = |g: &mut Geometry, ui: &mut Ui| g.register(ui, "first", slot(), 1.);
    assert!(pass(&ctx, input(), draw)["first"].visible);
}

#[test]
fn scroll_offsets_use_the_transformed_origin_and_final_clip_at_desktop_dpi() {
    let ctx = Context::default();
    let mut raw = input();
    raw.viewports
        .get_mut(&ViewportId::ROOT)
        .unwrap()
        .native_pixels_per_point = Some(1.5);
    let draw = |g: &mut Geometry, _: &mut Ui| {
        floating(&ctx, "scrolled", slot(), false, |ui| {
            ctx.set_transform_layer(
                ui.layer_id(),
                egui::emath::TSTransform::from_translation(vec2(-32., 8.)),
            );
            ui.set_clip_rect(slot().with_min_y(51.));
            g.register(ui, "fx", slot().with_min_x(-12.).with_min_y(20.), 1.25);
        });
    };
    pass(&ctx, raw.clone(), draw);
    let surface = pass(&ctx, raw, draw)["fx"];
    assert!(surface.visible);
    assert_eq!((surface.x, surface.y), (0, 89));
    assert_eq!((surface.scroll_x, surface.scroll_y), (66, 47));
    assert_eq!(surface.scale, 1.25);
}

fn pointer(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

#[test]
fn title_drag_and_body_click_keep_the_same_native_slot_in_the_current_frame() {
    use crate::wrapper::frame::{Frames, Layout};
    let ctx = Context::default();
    let mut frames = Frames::default();
    let mut layout = Layout::default();
    frames.open("fx", "Effect");
    let mut clicked = false;
    let mut draw = |events| {
        let mut button = Pos2::ZERO;
        let mut owner = None;
        let raw = RawInput {
            events,
            focused: true,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200., 800.))),
            ..Default::default()
        };
        let result = pass(&ctx, raw, |g, ui| {
            frames.show(ui, &mut layout, false, |ui, id, scale| {
                let control = ui.button("Toolbar");
                clicked |= control.clicked();
                button = control.rect.center();
                owner = Some(ui.layer_id());
                if clicked {
                    ui.add_space(20.);
                }
                g.register(ui, id, ui.available_rect_before_wrap(), scale);
            });
        });
        (result.get("fx").copied().unwrap_or(HIDDEN), button, owner)
    };
    draw(vec![]);
    draw(vec![]);
    let (before, _, owner) = draw(vec![]);
    assert!(before.visible);
    let frame = ctx.memory(|m| m.area_rect(owner.unwrap().id)).unwrap();
    let title = frame.center_top() + vec2(0., 18.);
    let end = title + vec2(72., 51.);
    draw(vec![Event::PointerMoved(title), pointer(title, true)]);
    let (moving, _, current) = draw(vec![Event::PointerMoved(end)]);
    assert_eq!(owner, current);
    assert!(moving.visible && moving.x > before.x && moving.y > before.y);
    let (released, button, _) = draw(vec![pointer(end, false)]);
    assert_eq!(released, moving);
    assert_eq!(
        draw(vec![Event::PointerMoved(button), pointer(button, true)]).0,
        released
    );
    let (expanded, _, current) = draw(vec![pointer(button, false)]);
    assert_eq!(current, owner);
    assert!(expanded.visible && expanded.y > released.y && expanded.height < released.height);
    assert!(clicked);
}

#[test]
fn overlapping_wrappers_follow_layer_order_and_ignore_their_own_frames() {
    let ctx = Context::default();
    let draw = |g: &mut Geometry, _: &mut Ui| {
        for (id, rect) in [("back", slot()), ("front", slot().translate(vec2(80., 0.)))] {
            floating(&ctx, id, rect, false, |ui| {
                g.register(ui, id, rect.shrink(5.), 1.)
            });
        }
    };
    pass(&ctx, input(), draw);
    let result = pass(&ctx, input(), draw);
    assert_eq!(result["back"], HIDDEN);
    assert!(result["front"].visible);
    let raised = pass(&ctx, input(), |g, ui| {
        raise(&ctx, LayerId::new(Order::Background, Id::new("back")));
        draw(g, ui);
    });
    assert!(raised["back"].visible);
    assert_eq!(raised["front"], HIDDEN);
    assert_eq!(pass(&ctx, input(), draw), raised);
}

#[test]
fn pinned_wrapper_stays_above_a_new_panel_and_tracks_its_layer_transform() {
    let ctx = Context::default();
    let draw = |g: &mut Geometry, _: &mut Ui| {
        floating(&ctx, "pinned", slot(), true, |ui| {
            g.register(ui, "fx", slot(), 1.);
            ctx.set_transform_layer(
                ui.layer_id(),
                egui::emath::TSTransform::from_translation(vec2(12., 7.)),
            );
        });
    };
    pass(&ctx, input(), draw);
    let result = pass(&ctx, input(), |g, ui| {
        draw(g, ui);
        floating(&ctx, "other", slot(), false, |_| {});
    });
    assert!(result["fx"].visible);
    assert_eq!((result["fx"].x, result["fx"].y), (32, 47));
}

#[test]
fn measured_menu_only_hides_the_covered_editor_until_the_first_clear_pass() {
    let ctx = Context::default();
    let menu = Id::new("zoom");
    for (open, modal) in [(true, false), (true, true), (true, false), (false, false)] {
        let result = pass(&ctx, input(), |g, ui| {
            g.register(ui, "fx", slot(), 1.);
            g.register(ui, "other", slot().translate(vec2(380., 0.)), 1.);
            if open {
                egui::Popup::open_id(&ctx, menu);
                egui::Popup::new(menu, ctx.clone(), pos2(50., 55.), ui.layer_id())
                    .open_memory(None)
                    .show(|ui| ui.set_min_size(vec2(60., 80.)));
            } else {
                egui::Popup::close_id(&ctx, menu);
            }
            if modal {
                egui::Modal::new(Id::new("confirm")).show(&ctx, |ui| ui.label("Confirm"));
            }
        });
        assert_eq!(result["fx"].visible, !open);
        assert_eq!(result["other"].visible, !modal);
    }
}

#[test]
fn docked_control_drag_does_not_turn_every_root_drag_into_a_wrapper_drag() {
    let ctx = Context::default();
    let control = Id::new("toolbar-drag");
    let desktop = Id::new("workspace-drag");
    for id in [control, desktop] {
        let result = pass(&ctx, input(), |g, ui| {
            egui::Panel::left(Id::new("dock"))
                .default_size(250.)
                .show(ui, |ui| {
                    ui.interact(
                        Rect::from_min_size(pos2(20., 10.), vec2(40., 20.)),
                        control,
                        egui::Sense::drag(),
                    );
                    g.register(ui, "fx", slot(), 1.);
                });
            ui.interact(
                Rect::from_min_size(pos2(370., 10.), vec2(40., 20.)),
                desktop,
                egui::Sense::drag(),
            );
            ctx.set_dragged_id(id);
        });
        assert_eq!(result["fx"].visible, id == control);
    }
}

#[test]
fn desktop_popups_modals_and_drags_block_in_the_opening_pass() {
    for action in ["popup", "modal", "drag"] {
        let ctx = Context::default();
        let result = pass(&ctx, input(), |g, ui| {
            g.register(ui, "fx", slot(), 1.);
            let id = Id::new(action);
            match action {
                "popup" => egui::Popup::open_id(&ctx, id),
                "modal" => {
                    egui::Modal::new(id).show(&ctx, |ui| ui.set_min_size(vec2(20., 20.)));
                }
                _ => ctx.set_dragged_id(id),
            }
        });
        assert_eq!(result["fx"], HIDDEN, "{action}");
    }
}

#[test]
fn minimized_and_unpainted_tabs_cannot_reuse_previous_geometry() {
    let mut raw = input();
    raw.viewports.get_mut(&ViewportId::ROOT).unwrap().minimized = Some(true);
    let result = pass(&Context::default(), raw, |g, ui| {
        g.register(ui, "fx", slot(), 1.)
    });
    assert_eq!(result["fx"], HIDDEN);
    let result = pass(&Context::default(), input(), |g, ui| {
        g.register(ui, "previous", slot(), 1.);
        g.begin();
        ui.set_invisible();
        g.register(ui, "inactive", slot(), 1.);
    });
    assert!(!result.contains_key("previous"));
    assert_eq!(result["inactive"], HIDDEN);
}
