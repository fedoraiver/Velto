use super::*;
use egui::{RawInput, Rect, ViewportEvent, ViewportId, ViewportInfo, pos2, vec2};

fn window() -> Detached {
    Detached {
        panel: Panel::Browser,
        pos: Some(pos2(40., 60.)),
        position_scale: cfg!(windows).then_some(1.),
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
    sample_in(&ctx, windows, window, time, info, |windows, window, ctx| {
        #[cfg(windows)]
        if windows.place(window, ctx, Vec::new) {
            return;
        }
        windows.update(window, ctx);
    })
}

fn sample_in(
    ctx: &Context,
    windows: &mut Windows,
    window: &mut Detached,
    time: f64,
    info: ViewportInfo,
    update: impl FnOnce(&mut Windows, &mut Detached, &Context),
) -> (ViewportBuilder, Vec<ViewportCommand>) {
    let id = window.panel.viewport();
    let mut raw = RawInput {
        viewport_id: id,
        time: Some(time),
        ..Default::default()
    };
    raw.viewports.insert(id, info);
    ctx.begin_pass(raw);
    let builder = windows.prepare(
        ctx,
        window,
        ViewportBuilder::default().with_window_level(if window.pinned {
            egui::WindowLevel::AlwaysOnTop
        } else {
            egui::WindowLevel::Normal
        }),
    );
    update(windows, window, ctx);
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
        (if cfg!(windows) { None } else { w.pos }, Some(w.size))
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
    windows.restore_layout();
    let (_, commands) = sample(&mut windows, &mut w, 0.8, end);
    assert_eq!(commands.len(), 2);
    let expected = w.pos.unwrap() / if cfg!(windows) { 1.25 } else { 1. };
    assert!(commands.iter().any(|cmd| matches!(cmd,
        ViewportCommand::OuterPosition(p) if (*p - expected).length() < 0.001)));
    assert!(commands.iter().any(|cmd| matches!(cmd,
        ViewportCommand::InnerSize(s) if *s == w.size)));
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
        (if cfg!(windows) { None } else { w.pos }, Some(w.size))
    );
}

#[test]
fn explicit_layout_save_and_restore_include_unsettled_moves() {
    let mut windows = Windows::default();
    let mut w = window();
    let moved = native(pos2(-300., 45.), vec2(432., 302.), 1.);
    let start = native(w.pos.unwrap(), w.size, 1.);
    sample(&mut windows, &mut w, 0., start);
    sample(&mut windows, &mut w, 0.1, moved.clone());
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

#[cfg(windows)]
#[test]
fn detached_windows_apply_mixed_dpi_placement_only_on_create_and_restore() {
    use super::placement::Monitor;
    use std::cell::Cell;

    let ctx = Context::default();
    ctx.set_embed_viewports(false);
    let mut windows = Windows::default();
    let all = [
        Monitor {
            work: Rect::from_min_max(pos2(-2560., -188.), pos2(0., 1212.)),
            scale: 1.25,
        },
        Monitor {
            work: Rect::from_min_max(pos2(0., 36.), pos2(1920., 1040.)),
            scale: 1.,
        },
        Monitor {
            work: Rect::from_min_max(pos2(1920., -800.), pos2(3000., 1040.)),
            scale: 1.5,
        },
    ];
    let mut left = Detached {
        pos: Some(pos2(-1440., -96.)),
        position_scale: Some(1.25),
        pinned: true,
        ..window()
    };
    let mut right = Detached {
        panel: Panel::Inspector,
        pos: Some(pos2(1500., -240.)),
        position_scale: Some(1.5),
        size: vec2(424., 244.),
        ..window()
    };
    let right_id = right.panel.viewport();
    let left_id = left.panel.viewport();
    let size = left.size;
    let right_size = right.size;
    let saved = serde_json::to_string(&[left.clone(), right.clone()]).unwrap();
    let calls = Cell::new(0);
    let sample = |windows: &mut Windows, w: &mut Detached, time, info, monitors: &[Monitor]| {
        sample_in(&ctx, windows, w, time, info, |windows, w, ctx| {
            if !windows.place(w, ctx, || {
                calls.set(calls.get() + 1);
                monitors.to_vec()
            }) {
                ctx.input(|input| windows.observe(w, input));
            }
        })
    };

    let initial = native(pos2(40., 60.), size, 1.);
    let (build, commands) = sample(&mut windows, &mut left, 0., initial, &all);
    assert_eq!(build.window_level, Some(egui::WindowLevel::AlwaysOnTop));
    assert_eq!(build.position, None);
    assert_eq!(build.inner_size, Some(size));
    assert!(matches!(commands.as_slice(),
        [ViewportCommand::InnerSize(s), ViewportCommand::OuterPosition(p)]
        if *s == size && *p == pos2(-1800., -120.)));
    let initial = native(pos2(40., 60.), right_size, 1.25);
    let (_, commands) = sample(&mut windows, &mut right, 0., initial, &all);
    assert!(matches!(commands.as_slice(),
        [ViewportCommand::InnerSize(s), ViewportCommand::OuterPosition(p)]
        if *s == right_size && *p == pos2(1800., -288.)));
    assert_eq!(calls.get(), 2);

    // The monitor goes away while the windows are open. Receiving a native
    // move (or changing pin) must not replay the saved placement.
    let left_native = native(pos2(-100., 72.), size, 1.);
    left.pinned = false;
    for t in [0.1, 0.2, 0.4] {
        let (builder, commands) =
            sample(&mut windows, &mut left, t, left_native.clone(), &all[1..]);
        assert_eq!(builder.window_level, Some(egui::WindowLevel::Normal));
        assert!(commands.is_empty());
    }
    assert_eq!(left.pos, Some(pos2(-100., 72.)));
    assert_eq!(calls.get(), 2);

    let [mut left, mut right]: [Detached; 2] = serde_json::from_str(&saved).unwrap();
    assert!(
        sample(
            &mut windows,
            &mut left,
            0.45,
            left_native.clone(),
            &all[1..]
        )
        .1
        .is_empty()
    );
    windows.restore_layout();
    let (_, commands) = sample(&mut windows, &mut left, 0.5, left_native, &all[1..]);
    assert!(matches!(commands.as_slice(),
        [ViewportCommand::InnerSize(s), ViewportCommand::OuterPosition(p)]
        if *s == size && *p == pos2(0., 36.)));
    let right_native = native(right.pos.unwrap(), right_size, 1.5);
    let (_, commands) = sample(
        &mut windows,
        &mut right,
        0.5,
        right_native.clone(),
        &all[1..],
    );
    assert!(matches!(commands.as_slice(),
        [ViewportCommand::InnerSize(s), ViewportCommand::OuterPosition(p)]
        if *s == right_size && *p == pos2(1500., -240.)));

    let left_native = native(pos2(0., 36.), size, 1.);
    for t in [0.6, 0.7, 0.9] {
        assert!(
            sample(&mut windows, &mut left, t, left_native.clone(), &all[1..])
                .1
                .is_empty()
        );
        assert!(
            sample(&mut windows, &mut right, t, right_native.clone(), &all[1..])
                .1
                .is_empty()
        );
    }
    assert_eq!(calls.get(), 4);
    assert_eq!(
        (left.panel.viewport(), left.pinned, left.pos, left.size),
        (left_id, true, Some(pos2(0., 36.)), size)
    );
    assert_eq!(
        (right.panel.viewport(), right.pinned, right.pos, right.size),
        (right_id, false, Some(pos2(1500., -240.)), right_size)
    );
}

#[cfg(windows)]
#[test]
fn placement_keeps_reachable_frames_and_recovers_legacy_positions_and_monitor_gaps() {
    use super::placement::{Monitor, position};

    let primary = Monitor {
        work: Rect::from_min_max(pos2(0., 40.), pos2(1920., 1080.)),
        scale: 1.,
    };
    let secondary = Monitor {
        work: Rect::from_min_max(pos2(-2600., -1200.), pos2(-1400., 0.)),
        scale: 1.5,
    };
    let monitors = [primary, secondary];
    let size = vec2(440., 600.);
    // An older file has no scale. At 100% this would miss the secondary.
    let legacy = pos2(-1000., -600.);
    assert_eq!(
        position(legacy, None, size, 1., 1., &monitors),
        pos2(-1500., -900.)
    );
    // The native title bar remains reachable even when part of the frame is off-screen.
    let edge = pos2(-2650., -400.);
    assert_eq!(
        position(edge, Some(1.), size, 1.25, 1.25, &monitors),
        edge / 1.25
    );
    // The display gap is inside the virtual desktop, but on neither monitor.
    let gap = pos2(-1100., 400.);
    assert_eq!(
        position(gap, Some(1.), size, 1., 1., &monitors),
        pos2(-2084., -960.)
    );
    let oversize = vec2(3000., 2000.);
    assert_eq!(position(gap, Some(1.), oversize, 1., 1., &monitors), gap);
    assert_eq!(
        position(pos2(-1100., 1200.), Some(1.), oversize, 1., 1., &monitors),
        pos2(0., 40.)
    );
}
