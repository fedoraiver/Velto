use super::*;
use egui::{RawInput, Rect, ViewportEvent, ViewportId, ViewportInfo, pos2, vec2};

fn window() -> Detached {
    Detached {
        panel: Panel::Browser,
        pos: Some(pos2(40., 60.)),
        size: vec2(300., 600.),
        pinned: false,
        previous_tab: None,
    }
}

fn native(pos: Pos2, size: Vec2, dpi: f32) -> ViewportInfo {
    ViewportInfo {
        parent: Some(ViewportId::ROOT),
        native_pixels_per_point: Some(dpi),
        inner_rect: Some(Rect::from_min_size(pos + vec2(8., 32.), size)),
        outer_rect: Some(Rect::from_min_size(pos, size + vec2(16., 40.))),
        ..Default::default()
    }
}

fn sample(
    windows: &mut Windows,
    window: &mut Detached,
    time: f64,
    info: ViewportInfo,
) -> (ViewportBuilder, Vec<ViewportCommand>) {
    let ctx = Context::default();
    ctx.set_embed_viewports(false);
    let id = window.panel.viewport();
    let mut raw = RawInput {
        viewport_id: id,
        time: Some(time),
        ..Default::default()
    };
    raw.viewports.insert(id, info);
    ctx.begin_pass(raw);
    let builder = windows.prepare(&ctx, window, ViewportBuilder::default());
    ctx.input(|i| windows.observe(window, i));
    let mut output = ctx.end_pass();
    output.textures_delta.clear();
    let mut commands = output.viewport_output.remove(&id).unwrap().commands;
    commands.retain(|cmd| {
        matches!(
            cmd,
            ViewportCommand::OuterPosition(_) | ViewportCommand::InnerSize(_)
        )
    });
    (builder, commands)
}

#[test]
fn native_drag_and_resize_never_echo_geometry_back_to_the_window_manager() {
    let mut windows = Windows::default();
    let mut w = window();
    let start = native(w.pos.unwrap(), w.size, 1.);
    let (mut initial, _) = sample(&mut windows, &mut w, 0., start);
    assert_eq!(
        (initial.position, initial.inner_size),
        (w.pos, Some(w.size))
    );
    let pos = pos2(-720.8, 63.2);
    let size = vec2(548.8, 416.);
    let end = native(pos, size, 1.25);
    for (time, info) in [
        (0.1, native(pos2(15., 30.), w.size, 1.)),
        (0.2, native(pos2(-50., 10.), vec2(480., 400.), 2.)),
        (0.3, end.clone()),
        (0.45, end.clone()),
        (0.55, end.clone()),
        (0.7, end.clone()),
    ] {
        let (builder, commands) = sample(&mut windows, &mut w, time, info);
        assert!(
            commands.is_empty(),
            "Unexpected geometry requests: {commands:?}"
        );
        assert_eq!((builder.position, builder.inner_size), (None, None));
        assert!(initial.patch(builder).0.is_empty());
        if time < 0.5 {
            assert_eq!((w.pos, w.size), (window().pos, window().size));
        } else {
            assert_eq!((w.pos, w.size), (Some(pos), size));
        }
    }
    // Reapply the original layout to an existing native window exactly once.
    w = window();
    let (_, commands) = sample(&mut windows, &mut w, 0.8, end);
    assert!(matches!(commands.as_slice(), [
        ViewportCommand::OuterPosition(p), ViewportCommand::InnerSize(s)
    ] if Some(*p) == w.pos && *s == w.size));
    let restored = native(w.pos.unwrap(), w.size, 1.);
    assert!(
        sample(&mut windows, &mut w, 0.9, restored.clone())
            .1
            .is_empty()
    );
    windows.retain(&[]);
    let (reopened, _) = sample(&mut windows, &mut w, 1., restored);
    assert_eq!(
        (reopened.position, reopened.inner_size),
        (w.pos, Some(w.size))
    );
}

#[test]
fn explicit_layout_save_and_restore_include_unsettled_moves() {
    let mut windows = Windows::default();
    let mut w = window();
    let moved = native(pos2(-300., 45.), vec2(432., 302.), 1.);
    sample(&mut windows, &mut w, 0., moved.clone());
    let mut snapshot = [w.clone()];
    windows.snapshot(&mut snapshot);
    assert_eq!(snapshot[0].pos, Some(pos2(-300., 45.)));
    assert_eq!(snapshot[0].size, vec2(432., 302.));
    assert!(w == window());
    windows.restore_layout();
    assert_eq!(sample(&mut windows, &mut w, 0.3, moved).1.len(), 2);
    assert!(w == window());
}

#[test]
fn transient_or_missing_native_bounds_preserve_the_normal_frame() {
    let mut windows = Windows::default();
    let mut w = window();
    for n in 0..5 {
        let mut info = native(pos2(-32000., -32000.), vec2(900., 700.), 1.);
        match n {
            0 => info.minimized = Some(true),
            1 => info.maximized = Some(true),
            2 => info.fullscreen = Some(true),
            3 => info.events.push(ViewportEvent::Close),
            _ => info.inner_rect = Some(Rect::NOTHING),
        }
        for time in [0., 0.3] {
            sample(&mut windows, &mut w, n as f64 + time, info.clone());
            assert!(w == window());
        }
    }
    let mut info = native(pos2(18., 22.), vec2(540., 320.), 1.);
    info.outer_rect = None;
    for time in [6., 6.3] {
        sample(&mut windows, &mut w, time, info.clone());
    }
    assert_eq!((w.pos, w.size), (window().pos, vec2(540., 320.)));
}
