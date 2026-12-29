use super::*;
use egui::{Event, Id, RawInput, pos2, vec2};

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
    // egui retains input areas for one more pass after the last draw.
    let draw = |g: &mut Geometry, ui: &mut Ui| g.register(ui, "first", slot(), 1.);
    pass(&ctx, input(), draw);
    assert!(pass(&ctx, input(), draw)["first"].visible);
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
