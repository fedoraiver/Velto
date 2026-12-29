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

#[cfg(windows)]
#[test]
fn child_moves_wait_for_a_scheduled_frame_without_filtering_input_or_lifecycle_events() {
    use native::forward;
    use std::time::{Duration, Instant};
    use winit::{
        dpi::{PhysicalPosition, PhysicalSize},
        event::{DeviceId, WindowEvent},
        event_loop::ControlFlow,
        window::WindowId,
    };

    let root = WindowId::from(1);
    let child = WindowId::from(2);
    let wait = ControlFlow::WaitUntil(Instant::now() + Duration::from_secs(60));
    for x in -120..120 {
        let moved = WindowEvent::Moved(PhysicalPosition::new(x, 90));
        assert!(!forward(Some(root), child, &moved, wait));
        assert!(forward(Some(root), root, &moved, wait));
        assert!(forward(None, child, &moved, wait));
    }
    // A native move loop can continue after winit's wakeup time.
    let last = WindowEvent::Moved(PhysicalPosition::new(120, 90));
    for flow in [ControlFlow::WaitUntil(Instant::now()), ControlFlow::Wait] {
        assert!(forward(Some(root), child, &last, flow));
    }
    for event in [
        WindowEvent::Resized(PhysicalSize::new(740, 480)),
        WindowEvent::CursorMoved {
            device_id: DeviceId::dummy(),
            position: PhysicalPosition::new(42., 50.),
        },
        WindowEvent::RedrawRequested,
        WindowEvent::Focused(true),
        WindowEvent::Occluded(false),
        WindowEvent::CloseRequested,
        WindowEvent::Destroyed,
    ] {
        assert!(forward(Some(root), child, &event, wait));
        assert!(forward(Some(root), root, &event, wait));
    }
}

#[test]
fn piano_moves_share_the_main_repaint_and_keep_the_last_normal_frame() {
    use crate::{Studio, layout::Op};
    use std::{cell::RefCell, rc::Rc, time::Duration};

    let (doc, state) = crate::arrangement::tests::document();
    let mut studio = Studio {
        doc: Some(Box::new(doc)),
        state,
        ..Default::default()
    };
    studio.desktop.workspace.apply(Op::Detach(Panel::Piano));
    let size = studio.desktop.workspace.windows[0].size;
    let id = Panel::Piano.viewport();
    let ctx = Context::default();
    ctx.set_embed_viewports(false);
    let info = Rc::new(RefCell::new(native(pos2(80., 90.), size, 1.)));
    let child = info.clone();
    let cached = RefCell::new(ViewportBuilder::default());
    Context::set_immediate_viewport_renderer(move |ctx, viewport| {
        assert_eq!(viewport.ids.this, id);
        let mut raw = ctx.input(|i| RawInput {
            viewport_id: id,
            viewports: i.raw.viewports.clone(),
            time: Some(i.time),
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            focused: true,
            ..Default::default()
        });
        raw.viewports.insert(id, child.borrow().clone());
        let mut builder = cached.borrow_mut();
        if builder.title.is_some() {
            let (commands, recreate) = builder.patch(viewport.builder);
            assert!(!recreate && commands.is_empty(), "{commands:?}");
        } else {
            *builder = viewport.builder;
        }
        let mut output = ctx.run_ui(raw, viewport.viewport_ui_cb);
        output.textures_delta.clear();
    });
    let frame = |studio: &mut Studio, time, minimized| {
        let mut raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280., 820.))),
            time: Some(time),
            focused: false,
            ..Default::default()
        };
        raw.viewports.get_mut(&ViewportId::ROOT).unwrap().minimized = Some(minimized);
        let mut output = ctx.run_ui(raw, |ui| assert!(studio.draw(ui, 0).is_none()));
        output.textures_delta.clear();
        assert!(
            output.viewport_output[&id]
                .commands
                .iter()
                .all(|cmd| !matches!(
                    cmd,
                    ViewportCommand::InnerSize(_) | ViewportCommand::OuterPosition(_)
                ))
        );
        output.viewport_output[&id].repaint_delay
    };
    for t in [0., 0.3, 0.6] {
        frame(&mut studio, t, false);
    }
    studio.saved = Some(studio.desktop.clone());
    for i in 1..=32 {
        let dpi = if i <= 16 { 1. } else { 1.5 };
        info.replace(native(pos2(80. - 10. * i as f32, 90.), size, dpi));
        let delay = frame(&mut studio, 0.6 + f64::from(i) * 0.01, false);
        assert!(!studio.can_save());
        assert_eq!(studio.views[1]["window"], "detached:piano");
        assert_eq!(studio.views[1]["windowFocus"], true);
        if i == 32 {
            assert_eq!(delay, Duration::MAX, "Redundant child repaint timer");
        }
    }
    let mut layout = studio.desktop.workspace.clone();
    studio.detached.snapshot(&mut layout.windows);
    assert_eq!(layout.windows[0].pos, Some(pos2(-240., 90.)));
    assert_eq!(
        layout.windows[0].position_scale,
        cfg!(windows).then_some(1.5)
    );
    assert!(frame(&mut studio, 1.2, true) < Duration::MAX);
    assert!(studio.can_save());
    assert!(studio.desktop.workspace == layout);
    info.borrow_mut().minimized = Some(true);
    assert_eq!(frame(&mut studio, 1.3, true), Duration::MAX);
    info.borrow_mut().minimized = Some(false);
    assert_eq!(frame(&mut studio, 1.4, false), Duration::MAX);
    info.borrow_mut().events.push(ViewportEvent::Close);
    frame(&mut studio, 1.5, false);
    assert!(studio.desktop.workspace.windows.is_empty());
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
