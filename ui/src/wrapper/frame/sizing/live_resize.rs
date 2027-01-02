//! Synthetic window passes only. No live editor, mailbox or GPU is needed.
use super::*;
use crate::wrapper::{geometry::Geometry, native};
use egui::{Event, Modifiers, PointerButton, RawInput, Sense, ViewportId, pos2};

const ORIGINAL: EditorMetrics = EditorMetrics {
    width: 1200,
    height: 720,
    dpi: 144,
    scale: 1.,
    scale_status: ScaleStatus::Applied,
};

fn input(events: Vec<Event>) -> RawInput {
    let mut input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1500., 960.))),
        focused: true,
        events,
        ..Default::default()
    };
    input
        .viewports
        .get_mut(&ViewportId::ROOT)
        .unwrap()
        .native_pixels_per_point = Some(1.5);
    input
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        pressed,
        button: PointerButton::Primary,
        modifiers: Modifiers::NONE,
    }
}

fn close(a: Vec2, b: Vec2) {
    assert!((a - b).abs().max_elem() < 0.002, "{a:?} vs {b:?}");
}

#[test]
fn corner_texture_follows_each_move_and_keeps_capture_at_the_real_client_size() {
    let ctx = Context::default();
    let mut sizing = Sizing::default();
    let mut p = Placement::default();
    let mut geometry = Geometry::default();
    let mut previous = Rect::NOTHING;
    ctx.run_ui(input(vec![]), |ui| {
        sizing.update(
            &ctx,
            &mut p,
            None,
            Some(NativeFit::measure(ui, ORIGINAL, 1.)),
            true,
        );
        previous = p.rect;
    })
    .drop_without_applying_deltas();
    let at = p.rect.right_bottom() - Vec2::splat(2.);
    ctx.run_ui(
        input(vec![Event::PointerMoved(at), button(at, true)]),
        |_| {},
    )
    .drop_without_applying_deltas();

    // Reverse twice, including two positions inside one whole-percent step.
    for (width, height, tools, zoom) in [
        (930., 560., 24., 116),
        (638., 381., 52., 79),
        (557., 333., 82., 69),
        (557., 334., 82., 69),
        (930., 560., 24., 116),
    ] {
        let mut painted = false;
        let body_size = vec2(width, height);
        let events = vec![Event::PointerMoved(at + body_size - vec2(800., 480.))];
        ctx.run_ui(input(events), |ui| {
            geometry.begin();
            let header = chrome::header_height(ui) + chrome::BODY_GAP;
            let inner = Rect::from_min_size(pos2(70., 65.), body_size + vec2(0., header + tools));
            let outer = inner.size() + window_frame(&ctx).total_margin().sum();
            let frame = ui.new_child(UiBuilder::new().max_rect(inner));
            let title = sizing.preview(&frame, previous, true);
            let mut content = inner;
            content.min.y += header;
            let mut child = ui.new_child(UiBuilder::new().max_rect(content));
            child.add_space(tools);
            let fit =
                NativeFit::measure(&child, ORIGINAL, 1.).with_texture(true, Some([1200, 720]));
            assert!(fit.previewing());
            let body = child.available_rect_before_wrap();
            close(body.size(), body_size);
            // A toolbar wrap can trigger a sizing pass. As in Studio, only
            // the final pass may publish an editor surface or accept input.
            if ctx.will_discard() {
                sizing.update(&ctx, &mut p, Some(previous), Some(fit), true);
                return;
            }
            native::show(&mut child, &mut geometry, "fx", 1., fit, |_, rect, r| {
                assert_eq!(r.sense, Sense::hover());
                assert_eq!(rect.min, body.min);
                let scale = (body_size / vec2(800., 480.)).min_elem();
                close(rect.size(), vec2(800., 480.) * scale);
                painted = true;
            });
            let surface = geometry.finish(&ctx).remove("fx").unwrap();
            assert!(surface.visible);
            assert_eq!(surface.scale, 1.);
            assert_eq!(surface.scroll_x, 0);
            assert_eq!(surface.scroll_y, 0);
            assert!(surface.width.abs_diff(((width * 1.5) as u32).min(1200)) <= 1);
            assert!(surface.height.abs_diff(((height * 1.5) as u32).min(720)) <= 1);
            p.rect = Rect::from_min_size(previous.min, outer);
            sizing.update(&ctx, &mut p, Some(previous), Some(fit), true);
            assert_eq!(p.zoom, 100);
            assert_eq!(fit.preview.unwrap().percent, zoom);
            assert_eq!(title, Some(zoom));
        })
        .drop_without_applying_deltas();
        assert!(painted);
        previous = p.rect;
    }
    ctx.run_ui(input(vec![button(at, false)]), |ui| {
        let corner = sizing.corner.unwrap();
        Preview::drag(corner, 116).publish(ui);
        let child = ui.new_child(
            UiBuilder::new().max_rect(Rect::from_min_size(Pos2::ZERO, vec2(930., 560.))),
        );
        let fit = NativeFit::measure(&child, ORIGINAL, 1.).with_texture(true, Some([1200, 720]));
        sizing.update(&ctx, &mut p, None, Some(fit), true);
    })
    .drop_without_applying_deltas();
    assert_eq!(p.zoom, 116);
    assert!(sizing.corner.is_none());
}

#[test]
fn corner_texture_waits_for_matching_zoom_dpi_and_presented_image() {
    let ctx = Context::default();
    ctx.run_ui(input(vec![]), |ui| {
        ui.style_mut().animation_time = 0.;
        let body = Rect::from_min_size(pos2(32., 70.), vec2(684., 390.));
        let target = EditorMetrics {
            width: 948,
            height: 569,
            scale: 0.79,
            ..ORIGINAL
        };
        let corner = Corner::start(&ctx, body, body.left_top(), vec2(800., 480.)).unwrap();
        Preview::drag(corner, 79).release(&ctx).publish(ui);
        for (metrics, presented, image) in [
            (ORIGINAL, true, [1200, 720]),
            (
                EditorMetrics {
                    scale: 1.16,
                    ..target
                },
                true,
                [948, 569],
            ),
            (EditorMetrics { dpi: 192, ..target }, true, [948, 569]),
            (
                EditorMetrics {
                    scale_status: ScaleStatus::Unrequested,
                    ..target
                },
                true,
                [948, 569],
            ),
            (target, false, [948, 569]),
            (target, true, [1000, 500]),
        ] {
            let fit = NativeFit::measure(ui, metrics, 0.79).with_texture(presented, Some(image));
            assert!(fit.previewing());
            let rect = fit.preview_rect(ui, body).unwrap();
            close(rect.max.to_vec2(), body.max.to_vec2());
            assert!(rect.width() <= 632.002 && rect.height() <= 379.202);
            assert!(
                (rect.width() / rect.height() - image[0] as f32 / image[1] as f32).abs() < 0.0001
            );
        }
        let fit = NativeFit::measure(ui, target, 0.79);
        assert!(!fit.with_texture(true, Some([948, 569])).previewing());
        assert!(!fit.with_texture(false, None).previewing());
        assert!(
            !NativeFit::measure(ui, target, 1.25)
                .with_texture(false, Some([948, 569]))
                .previewing()
        );
        for status in [ScaleStatus::Unsupported, ScaleStatus::Error] {
            let fixed = EditorMetrics {
                scale: 0.79,
                scale_status: status,
                ..ORIGINAL
            };
            let fit = NativeFit::measure(ui, fixed, 0.79).with_texture(true, Some([1200, 720]));
            assert!(!fit.previewing());
            assert!(native::hint(Some(fixed), 0.79).is_some());
            close(fit.client(), vec2(800., 480.));
        }
    })
    .drop_without_applying_deltas();
    // Reusing an egui context never reuses another pass's pending projection.
    ctx.run_ui(input(vec![]), |ui| {
        let fit = NativeFit::measure(ui, ORIGINAL, 0.79).with_texture(false, Some([1200, 720]));
        assert!(!fit.previewing());
    })
    .drop_without_applying_deltas();
}

#[test]
fn corner_texture_keeps_the_opposite_corner_and_skips_edge_drags() {
    let ctx = Context::default();
    let body = Rect::from_min_size(pos2(32.25, 41.5), vec2(732., 425.));
    let reference = vec2(800., 480.);
    ctx.run_ui(input(vec![]), |ui| {
        for edge in [
            body.left_center(),
            body.right_center(),
            body.center_top(),
            body.center_bottom(),
        ] {
            assert!(Corner::start(&ctx, body, edge, reference).is_none());
        }
        for (press, anchor) in [
            (body.left_top(), vec2(1., 1.)),
            (body.left_bottom(), vec2(1., 0.)),
            (body.right_top(), vec2(0., 1.)),
            (body.right_bottom(), Vec2::ZERO),
        ] {
            let corner = Corner::start(&ctx, body, press, reference).unwrap();
            Preview::drag(corner, 80).release(&ctx).publish(ui);
            let fit = NativeFit::measure(ui, ORIGINAL, 0.8).with_texture(false, Some([1200, 720]));
            ui.style_mut().animation_time = 0.15;
            let initial = fit.preview_rect(ui, body).unwrap();
            ui.style_mut().animation_time = 0.;
            let settled = fit.preview_rect(ui, body).unwrap();
            assert!(initial.height() > settled.height());
            close(settled.size(), vec2(640., 384.));
            for rect in [initial, settled] {
                assert!(body.contains_rect(rect));
                close(rect.min - body.min, (body.size() - rect.size()) * anchor);
            }
        }
        let corner = Corner::start(&ctx, body, body.right_bottom(), reference).unwrap();
        let zoom = NativeFit::measure(ui, ORIGINAL, 1.)
            .viewport_percent(ui.available_rect_before_wrap().size(), reference);
        Preview::drag(corner, zoom).publish(ui);
        let fit = NativeFit::measure(ui, ORIGINAL, 1.).with_texture(false, Some([1000, 500]));
        let wide = Rect::from_min_size(body.min, vec2(1000., 500.));
        close(fit.preview_rect(ui, wide).unwrap().size(), wide.size());
    })
    .drop_without_applying_deltas();
}

#[test]
fn corner_texture_cancel_restores_the_viewport_without_committing_the_zoom() {
    for event in [Event::PointerGone, Event::WindowFocused(false)] {
        let ctx = Context::default();
        let mut p = Placement::default();
        let original = p.clone();
        let corner = Corner::start(&ctx, p.rect, p.rect.right_bottom(), vec2(800., 480.)).unwrap();
        let mut sizing = Sizing {
            corner: Some(corner),
            ..Default::default()
        };
        p.rect.max += vec2(80., 48.);
        ctx.run_ui(input(vec![event, button(p.rect.max, false)]), |ui| {
            let mut fit = NativeFit::measure(ui, ORIGINAL, 1.);
            fit.preview = Some(Preview::drag(corner, 112));
            sizing.update(&ctx, &mut p, Some(original.rect), Some(fit), true);
        })
        .drop_without_applying_deltas();
        assert_eq!(p, original);
        assert!(sizing.corner.is_none() && sizing.released.is_none());
    }
}
