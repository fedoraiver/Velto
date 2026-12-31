use super::*;
use crate::window_frame::Mode;
use serde_json::json;

fn pointer(pos: Pos2, pressed: bool) -> Vec<Event> {
    vec![
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        },
    ]
}

fn custom_window() -> Studio {
    let mut studio = Studio {
        window_frame: Mode::Client,
        ..Default::default()
    };
    studio.draft.dirty = true;
    studio
}

fn named_project(title: &str) -> Document {
    serde_json::from_value(json!({
        "file": "private/project.velto", "source": "", "revision": 3,
        "project": {
            "id": "demo", "id_persisted": true, "title": title,
            "tempo": 120, "meter": [4, 4], "bars": 8, "sections": [], "tracks": []
        }
    }))
    .unwrap()
}

fn control(ctx: &Context, key: &str) -> Option<Response> {
    ctx.read_response(Id::new("header").with(key))
}

fn frame(ctx: &Context, studio: &mut Studio, events: Vec<Event>, maximized: bool) -> FullOutput {
    let size = if maximized {
        vec2(1360., 850.)
    } else {
        vec2(1024., 690.)
    };
    frame_at(ctx, studio, events, maximized, size, 1.)
}

fn frame_at(
    ctx: &Context,
    studio: &mut Studio,
    events: Vec<Event>,
    maximized: bool,
    size: Vec2,
    dpi: f32,
) -> FullOutput {
    let doc = studio.doc.as_deref().cloned().unwrap_or_else(|| Document {
        file: "Project.veltopack".into(),
        source: String::new(),
        project: None,
        error: None,
        revision: 1,
    });
    let mut input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
        focused: true,
        events,
        ..Default::default()
    };
    let viewport = input.viewports.entry(ViewportId::ROOT).or_default();
    viewport.maximized = Some(maximized);
    viewport.native_pixels_per_point = Some(dpi);
    let mut out = ctx.run_ui(input, |ui| {
        let height = studio.desktop.titlebar.height(&studio.desktop.theme);
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(size.x, height));
        let mut bar = ui.new_child(
            UiBuilder::new()
                .id(Id::new("header"))
                .max_rect(rect)
                .layout(Layout::left_to_right(Align::Center)),
        );
        bar.set_clip_rect(rect);
        if let Some(action) = studio.header(&mut bar, &doc) {
            assert_eq!(action, Action::Settings);
            assert!(studio.execute(action, &doc, ui.ctx()).is_none());
        }
        if studio.settings.open {
            assert!(
                studio
                    .settings
                    .draw(
                        ui.ctx(),
                        &mut studio.desktop,
                        &mut studio.extensions,
                        &studio.state,
                        Some(&doc),
                        false,
                    )
                    .is_none()
            );
        }
        studio.window_frame.update(ui);
    });
    out.textures_delta.clear();
    out
}

fn has_text(out: &FullOutput, label: &str) -> bool {
    out.shapes
        .iter()
        .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == label))
}

fn text_rect(out: &FullOutput, label: &str) -> Rect {
    let mut rects = out.shapes.iter().filter_map(|s| match &s.shape {
        Shape::Text(t) if t.galley.text() == label => {
            Some(t.galley.rect.translate(t.pos.to_vec2()))
        }
        _ => None,
    });
    let rect = rects.next().unwrap_or_else(|| panic!("Missing {label}"));
    assert!(rects.next().is_none());
    rect
}

fn has_command(out: &FullOutput, cmd: ViewportCommand) -> bool {
    out.viewport_output[&ViewportId::ROOT]
        .commands
        .contains(&cmd)
}

fn assert_wide_header(prefs: Preferences, compact: bool, settings_left: bool) {
    let ctx = Context::default();
    let mut studio = custom_window();
    studio.desktop.titlebar = prefs;
    let out = frame(&ctx, &mut studio, vec![], true);
    assert_eq!(has_text(&out, "Velto"), prefs.wordmark);
    assert_eq!(has_text(&out, "Menu"), compact);
    assert_eq!(has_text(&out, "File"), !compact);
    let settings = control(&ctx, "settings").unwrap().rect;
    let caption = control(&ctx, "caption").unwrap().rect;
    if settings_left {
        assert_eq!(settings.right(), caption.left());
    } else {
        assert_eq!(caption.right(), settings.left());
    }
}

#[test]
fn titlebar_defaults_collapse_menus_and_place_settings_on_the_left() {
    let prefs = crate::Desktop::default().titlebar;
    let theme = Theme {
        panel: Color32::from_rgb(24, 35, 46),
        text: Color32::from_rgb(210, 220, 230),
        ..Default::default()
    };
    assert_eq!(prefs.height(&theme), 32.);
    assert_eq!(prefs.button_width(), 36.);
    assert_eq!(prefs.theme(theme), theme);
    assert!(prefs.wordmark && prefs.compact_menu && prefs.settings_left);
    assert_wide_header(prefs, true, true);
    for value in [json!(null), json!({}), json!({"titlebar": {}})] {
        assert_eq!(crate::Desktop::load(value).unwrap().titlebar, prefs);
    }
    for (fields, compact, left) in [
        (json!({"compact_menu": false}), false, true),
        (json!({"settings_left": false}), true, false),
    ] {
        let desktop = crate::Desktop::load(json!({"titlebar": fields})).unwrap();
        assert_wide_header(desktop.titlebar, compact, left);
    }
}

#[test]
fn compact_titlebar_skips_expanded_menu_measurements_until_needed() {
    let ctx = Context::default();
    let theme = Theme::default();
    let mut prefs = Preferences::default();
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1360., 40.))),
        ..Default::default()
    };
    ctx.run_ui(input, |ui| {
        let mut measurements = 0;
        let mut expanded_width = 0.;
        for (compact, scripts, expected) in [
            (true, false, 0),
            (true, true, 0),
            (false, false, 1),
            (false, true, 2),
            (true, true, 2),
        ] {
            prefs.compact_menu = compact;
            let measure = || {
                measurements += 1;
                Geometry::menu_width(ui, &theme, false, scripts)
            };
            let g = Geometry::new(ui, &theme, &prefs, false, true, Some(measure), None);
            assert_eq!(measurements, expected);
            assert_eq!(g.compact, compact);
            assert!(g.menus.is_positive());
            if !compact {
                assert!(g.menus.width() > expanded_width);
                expanded_width = g.menus.width();
            }
        }
    })
    .drop_without_applying_deltas();
}

#[test]
fn reset_title_bar_restores_the_default_layout() {
    let mut prefs: Preferences = serde_json::from_value(json!({
        "height": 40, "button_width": 42, "wordmark": false,
        "compact_menu": false, "settings_left": false,
        "background": [3, 4, 5, 255], "text": [80, 90, 100, 255]
    }))
    .unwrap();
    let ctx = Context::default();
    ctx.global_style_mut(|style| style.animation_time = 0.);
    let mut draw = |events| {
        let mut out = ctx.run_ui(
            RawInput {
                events,
                ..Default::default()
            },
            |ui| prefs.ui(ui, false),
        );
        out.textures_delta.clear();
        out
    };
    for label in ["Title bar", "Reset title bar"] {
        let pos = text_rect(&draw(vec![]), label).center();
        draw(pointer(pos, true));
        draw(pointer(pos, false));
    }
    assert_eq!(prefs, Preferences::default());
    assert_wide_header(prefs, true, true);
}

#[test]
fn titlebar_preferences_round_trip_without_restoring_empty_bindings() {
    let desktop = crate::Desktop::load(json!({
        "titlebar": {
            "height": 44, "button_width": 48, "wordmark": false, "settings_left": false,
            "compact_menu": false, "background": [3, 4, 5, 255], "text": [80, 90, 100, 255]
        },
        "keys": [], "mouse_bindings": []
    }))
    .unwrap();
    let prefs = desktop.titlebar;
    let restored = crate::Desktop::load(serde_json::to_value(desktop).unwrap()).unwrap();
    assert_eq!(restored.titlebar, prefs);
    assert!(restored.keys.is_empty() && restored.mouse_bindings.is_empty());
    let themed = prefs.theme(restored.theme.base);
    assert_eq!(prefs.height(&themed), 44.);
    assert_eq!(prefs.button_width(), 48.);
    assert_eq!(themed.panel, Color32::from_rgb(3, 4, 5));
    assert_eq!(themed.text, Color32::from_rgb(80, 90, 100));
    assert!(!prefs.compact_menu && !prefs.settings_left && !prefs.wordmark);
    assert_wide_header(restored.titlebar, false, false);
}

#[test]
fn narrow_and_wide_layouts_reserve_the_caption_and_resize_edges() {
    let ctx = Context::default();
    let mut output = ctx.run_ui(RawInput::default(), |ui| {
        for width in [390., 540., 780., 1360.] {
            for zh in [false, true] {
                for left in [false, true] {
                    let mut prefs = Preferences::default();
                    prefs.compact_menu = false;
                    prefs.settings_left = left;
                    let theme = Theme::default();
                    let rect = Rect::from_min_size(Pos2::ZERO, vec2(width, prefs.height(&theme)));
                    let bar = layout::child(
                        ui,
                        rect,
                        Id::new((width as u32, zh, left)),
                        Layout::left_to_right(Align::Center),
                    );
                    let g = Geometry::new(
                        &bar,
                        &theme,
                        &prefs,
                        zh,
                        true,
                        Some(|| Geometry::menu_width(&bar, &theme, zh, true)),
                        Some("Build mismatch"),
                    );
                    let caption = g.caption(rect.center().x, 10_000.);
                    assert!(caption.width() > unsaved::WIDTH);
                    assert_eq!(caption, g.drag);
                    if left {
                        assert_eq!(g.settings.right(), caption.left());
                        assert_eq!(caption.right(), g.minimize.left());
                    } else {
                        assert_eq!(caption.right(), g.settings.left());
                        assert_eq!(g.settings.right(), g.minimize.left());
                    }
                    for r in [
                        g.logo, g.warning, g.menus, g.settings, g.minimize, g.maximize, g.close,
                    ] {
                        assert!(r.is_positive() && rect.contains_rect(r) && r.top() >= 4.);
                        assert!(r.right() <= caption.left() || r.left() >= caption.right());
                    }
                    assert!(g.minimize.right() <= g.maximize.left());
                    assert!(g.maximize.right() <= g.close.left());
                    if width == 390. {
                        assert!(g.compact);
                    }
                    if width == 1360. {
                        assert!(g.wordmark && !g.compact);
                        assert_eq!(g.caption(rect.center().x, 60.).center(), rect.center());
                    }
                }
            }
        }
    });
    output.textures_delta.clear();
}

#[test]
fn desktop_discovery_prefix_survives_unsaved_edits() {
    assert!(INITIAL_TITLE.starts_with("Velto · "));
    let doc = named_project("Project");
    let mut caption = Caption::new(&doc, "Sketch.veltopack", false);
    assert_eq!(caption.window_title(), "Velto · Project");
    caption.dirty = true;
    assert_eq!(caption.window_title(), "Velto · Project *");
}

#[test]
fn caption_uses_one_basename_and_never_falls_back_to_the_working_copy() {
    for path in [
        "Sketch.veltopack",
        "/home/studio/Sketch.veltopack",
        r"\\?\C:\Projects\Sketch.veltopack",
        r"\\?\UNC\studio\share/mixed\Sketch.veltopack",
    ] {
        let doc = named_project("Session");
        assert_eq!(
            Caption::new(&doc, path, false).file,
            Some("Sketch.veltopack")
        );
        for title in ["", "   ", "Sketch.veltopack"] {
            let doc = named_project(title);
            let caption = Caption::new(&doc, path, false);
            assert_eq!(caption.name, "Sketch.veltopack");
            assert_eq!(caption.file, None);
        }
    }
    let doc = named_project("");
    let caption = Caption::new(&doc, crate::sessions::project_path(None, &doc), true);
    assert_eq!(caption.name, "Velto");
    assert_eq!(caption.file, None);
    assert!(!caption.window_title().contains("project.velto"));
}

#[test]
fn project_package_and_dot_share_a_centered_drag_target() {
    let ctx = Context::default();
    ctx.enable_accesskit();
    ctx.global_style_mut(|style| style.interaction.tooltip_delay = 0.);
    let mut studio = custom_window();
    studio.doc = Some(Box::new(named_project("First take")));
    let path = r"\\?\C:\Projects\Sketch.veltopack";
    studio
        .collection
        .set_package(json!({"path": path, "dirty": false}));
    let mut run = |events| frame_at(&ctx, &mut studio, events, false, vec2(1360., 800.), 2.);
    let out = run(vec![]);
    let name = text_rect(&out, "First take");
    let file = text_rect(&out, "Sketch.veltopack");
    let dot = control(&ctx, "unsaved").unwrap().rect;
    let project = control(&ctx, "project").unwrap().rect;
    assert!(has_unsaved_dot(&out, false));
    assert!(!has_text(&out, path) && !has_text(&out, "private/project.velto"));
    assert!(name.right() < file.left() && file.right() <= dot.left() + 0.5);
    let group = project.union(dot);
    assert!((group.center().x - 680.).abs() < 0.5);
    assert!(control(&ctx, "caption").unwrap().rect.contains_rect(group));
    let tip = format!("First take\n{}\nUnsaved", widgets::display_path(path));
    run(vec![Event::PointerMoved(file.center())]);
    run(vec![]);
    assert!(has_text(&run(vec![]), &tip));
    for start in [name.center(), file.center(), dot.center()] {
        let end = start + vec2(24., 0.);
        assert!(window_actions(&run(pointer(start, true))).is_empty());
        assert_eq!(
            window_actions(&run(vec![Event::PointerMoved(end)])),
            [ViewportCommand::StartDrag]
        );
        assert!(window_actions(&run(pointer(end, false))).is_empty());
    }
    assert_eq!(studio.collection.package["path"], path);
    assert!(!studio.settings.open);
}

#[test]
fn long_unicode_labels_elide_independently_before_the_unsaved_dot() {
    let ctx = Context::default();
    ctx.enable_accesskit();
    let mut studio = custom_window();
    studio.desktop.titlebar.compact_menu = true;
    let title = "Overture \u{1f3b5} ".repeat(16);
    let file = format!("{}.veltopack", "Cafe\u{301}\u{65c5}\u{7a0b}".repeat(24));
    studio.doc = Some(Box::new(named_project(&title)));
    studio
        .collection
        .set_package(json!({"path": format!("home/{file}"), "dirty": true}));
    let out = frame_at(&ctx, &mut studio, vec![], false, vec2(390., 540.), 1.5);
    let drag = control(&ctx, "caption").unwrap().rect;
    let dot = control(&ctx, "unsaved").unwrap().rect;
    assert!(has_unsaved_dot(&out, false) && drag.contains_rect(dot));
    for label in [&title, &file] {
        assert!(out.shapes.iter().any(|s| matches!(&s.shape, Shape::Text(t)
            if t.galley.text() == label && t.galley.elided
                && t.pos.x >= drag.left() - 1.
                && t.pos.x + t.galley.size().x <= dot.left() + 1.)));
    }
}

#[test]
fn status_bar_keeps_feedback_without_repeating_the_package() {
    let ctx = Context::default();
    let mut studio = custom_window();
    let doc = named_project("First take");
    studio
        .collection
        .set_package(json!({"path": "home/Sketch.veltopack", "dirty": true}));
    let status = |studio: &mut Studio| {
        let mut output = ctx.run_ui(RawInput::default(), |ui| {
            ui.horizontal(|ui| studio.status_bar(ui, &doc, 8080));
        });
        output.textures_delta.clear();
        assert!(has_text(&output, "Messages"));
        assert!(has_text(&output, "127.0.0.1:8080"));
        assert!(!has_text(&output, "Sketch.veltopack"));
        assert!(!has_text(&output, "First take"));
        output
    };
    status(&mut studio);
    studio.state.export = Some(velto_protocol::ExportStatus {
        path: "output.wav".into(),
        frames: 4,
        written: 1,
        done: false,
        error: None,
    });
    let progress = "Export audio  25%";
    assert!(has_text(&status(&mut studio), progress));
    studio.offline = Some("Disconnected".into());
    let offline = status(&mut studio);
    assert!(has_text(&offline, "Disconnected") && !has_text(&offline, progress));
    studio.offline = None;
    studio.state.export.as_mut().unwrap().done = true;
    assert!(!has_text(&status(&mut studio), progress));
}

fn has_unsaved_dot(out: &FullOutput, zh: bool) -> bool {
    let label = tr(zh, "Unsaved changes");
    out.platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .any(|(_, node)| {
            node.role() == accesskit::Role::Image
                && node.label() == Some(label.as_str())
                && !node.supports_action(accesskit::Action::Click)
        })
}

#[test]
fn unsaved_dot_tracks_only_the_callers_package_and_source() {
    let ctx = Context::default();
    ctx.enable_accesskit();
    let mut studio = custom_window();
    let mut other = custom_window();
    let package = |dirty: bool| json!({"path": "Project.veltopack", "dirty": dirty});
    other.collection.set_package(package(true));
    studio.collection.set_package(package(false));
    studio.draft.dirty = false;
    studio.desktop.titlebar.compact_menu = true;
    let visible = |studio: &mut Studio| has_unsaved_dot(&frame(&ctx, studio, vec![], false), false);
    assert!(visible(&mut other));
    assert!(!visible(&mut studio));
    studio.draft.dirty = true;
    assert!(visible(&mut studio));
    studio.collection.set_package(package(true));
    assert!(visible(&mut studio));
    studio.draft.dirty = false;
    studio.collection.pending = true;
    assert!(visible(&mut studio));
    studio.collection.pending = false;
    studio.error = true;
    studio.notice = "Revision conflict".into();
    assert!(visible(&mut studio));
    studio.collection.set_package(package(false));
    assert!(!visible(&mut studio));
    studio.collection.disconnect();
    studio.offline = Some("Disconnected".into());
    assert!(!visible(&mut studio));
    studio.draft.dirty = true;
    assert!(visible(&mut studio));
    let mut waiting = ctx.run_ui(RawInput::default(), |ui| studio.waiting_header(ui));
    waiting.textures_delta.clear();
    assert!(!has_unsaved_dot(&waiting, false));
    assert!(has_command(
        &waiting,
        ViewportCommand::Title(INITIAL_TITLE.into())
    ));
}

#[test]
fn unsaved_dot_has_a_fixed_noninteractive_slot_at_high_dpi() {
    for (dpi, zh, left) in [(1.5, false, false), (2., true, true)] {
        let ctx = Context::default();
        ctx.enable_accesskit();
        ctx.global_style_mut(|style| style.interaction.tooltip_delay = 0.);
        let mut studio = custom_window();
        studio.settings.zh = zh;
        studio.desktop.titlebar.settings_left = left;
        let color = Color32::from_rgb(197, 123, 37);
        studio.desktop.theme.base.warning = color;
        let run = |studio: &mut Studio, events| {
            frame_at(&ctx, studio, events, false, vec2(390., 540.), dpi)
        };
        let targets = || {
            ["caption", "settings", "Minimize", "Maximize", "project"]
                .map(|key| control(&ctx, key).unwrap().rect)
        };
        studio.draft.dirty = false;
        let clean = run(&mut studio, vec![]);
        let before = targets();
        studio.draft.dirty = true;
        let dirty = run(&mut studio, vec![]);
        assert_eq!(dirty.pixels_per_point, dpi);
        assert_eq!(targets(), before);
        assert!(has_unsaved_dot(&dirty, zh));
        let dot = control(&ctx, "unsaved").unwrap();
        assert_eq!(dot.sense, Sense::hover());
        assert_eq!(dot.rect.width(), unsaved::WIDTH);
        assert_eq!(dot.rect.left(), before[4].right());
        assert!(before[0].contains_rect(before[4].union(dot.rect)));
        assert!(dot.rect.right() <= before[1].left() || dot.rect.left() >= before[1].right());
        assert!(dot.rect.right() <= before[2].left());
        let pos = dot.rect.center();
        let painted = |out: &FullOutput| {
            out.shapes
                .iter()
                .any(|s| matches!(&s.shape, Shape::Circle(c) if c.center == pos && c.fill == color))
        };
        assert!(!painted(&clean) && painted(&dirty));
        run(&mut studio, vec![Event::PointerMoved(pos)]);
        run(&mut studio, vec![]);
        assert!(has_text(
            &run(&mut studio, vec![]),
            &tr(zh, "Unsaved changes")
        ));
        for pressed in [true, false] {
            assert!(window_actions(&run(&mut studio, pointer(pos, pressed))).is_empty());
        }
        assert!(!studio.settings.open);
        let minimize = before[2].center();
        run(&mut studio, pointer(minimize, true));
        assert_eq!(
            window_actions(&run(&mut studio, pointer(minimize, false))),
            [ViewportCommand::Minimized(true)]
        );
    }
}

#[test]
fn ui_path_caption_hover_includes_the_package_and_unsaved_marker() {
    let ctx = Context::default();
    ctx.global_style_mut(|style| {
        style.animation_time = 0.;
        style.interaction.tooltip_delay = 0.;
    });
    let mut studio = custom_window();
    let raw = r"\\?\C:\Studio\Sketch.veltopack";
    studio.collection.package = json!({"path":raw, "dirty":true});
    frame(&ctx, &mut studio, vec![], false);
    let pos = control(&ctx, "project").unwrap().rect.center();
    frame(&ctx, &mut studio, vec![Event::PointerMoved(pos)], false);
    frame(&ctx, &mut studio, vec![], false);
    let hover = frame(&ctx, &mut studio, vec![], false);
    let shown = if cfg!(windows) {
        r"C:\Studio\Sketch.veltopack"
    } else {
        raw
    };
    assert!(has_text(
        &hover,
        &format!("Sketch.veltopack\n{shown}\nUnsaved")
    ));
    assert_eq!(studio.collection.package["path"], raw);
}

#[test]
fn compact_header_elides_the_package_name_but_not_its_unsaved_state() {
    let ctx = Context::default();
    let mut studio = Studio {
        window_frame: Mode::Client,
        ..Default::default()
    };
    studio.desktop.titlebar.compact_menu = true;
    let name = format!("{}.veltopack", "Long project name ".repeat(10));
    studio.collection.package = json!({"path": format!("folder/{name}"), "dirty": true});
    let doc = Document {
        file: "working-copy.velto".into(),
        source: String::new(),
        project: None,
        error: None,
        revision: 3,
    };
    let mut out = ctx.run_ui(RawInput::default(), |ui| {
        let mut bar = layout::child(
            ui,
            Rect::from_min_size(Pos2::ZERO, vec2(390., 32.)),
            Id::new("header"),
            Layout::left_to_right(Align::Center),
        );
        assert!(studio.header(&mut bar, &doc).is_none());
    });
    out.textures_delta.clear();
    assert!(has_text(&out, "Menu") && has_text(&out, "Settings"));
    assert!(out.shapes.iter().any(|s| matches!(&s.shape, Shape::Text(t)
        if t.galley.text() == name && t.galley.elided)));
    assert!(has_command(
        &out,
        ViewportCommand::Title(format!("Velto · {name} *"))
    ));
}

#[test]
fn version_popup_keeps_build_details_out_of_the_window_title() {
    let ctx = Context::default();
    let mut engine = velto_protocol::build_info();
    engine["id"] = "other".into();
    engine["commit"] = "engine-commit".into();
    let mut studio = custom_window();
    studio.engine_build = Some(engine);
    let mut run = |events| frame(&ctx, &mut studio, events, false);
    let out = run(vec![]);
    assert!(has_command(
        &out,
        ViewportCommand::Title("Velto · Project.veltopack *".into())
    ));
    assert!(has_text(&out, "Build mismatch"));
    assert!(!has_text(&out, "engine-commit"));
    assert!(!Popup::is_any_open(&ctx));
    let logo = pos2(18., 16.);
    run(pointer(logo, true));
    run(pointer(logo, false));
    let details = run(vec![]);
    assert!(has_text(&details, "engine-commit"));
    assert!(has_text(
        &details,
        velto_protocol::build_info()["built_at"].as_str().unwrap()
    ));
    assert!(Popup::is_any_open(&ctx));
}

#[test]
fn drag_double_click_and_window_buttons_have_separate_targets() {
    for maximized in [false, true] {
        let ctx = Context::default();
        let mut studio = custom_window();
        let mut run = |events| frame(&ctx, &mut studio, events, maximized);
        run(vec![]);
        let drag = control(&ctx, "caption").unwrap().rect;
        let center = drag.center();
        run(pointer(center, true));
        run(pointer(center, false));
        run(pointer(center, true));
        assert!(has_command(
            &run(pointer(center, false)),
            ViewportCommand::Maximized(!maximized)
        ));
        run(pointer(center, true));
        assert!(has_command(
            &run(vec![Event::PointerMoved(center + vec2(24., 0.))]),
            ViewportCommand::StartDrag
        ));
        run(pointer(center + vec2(24., 0.), false));
        let maximize = control(&ctx, "Maximize").unwrap().rect;
        let max = maximize.center();
        let step = vec2(maximize.width(), 0.);
        run(pointer(maximize.left_center() + vec2(1., 0.), true));
        let outside = run(pointer(maximize.left_center() - vec2(1., 0.), false));
        assert!(window_actions(&outside).is_empty());
        let settings = control(&ctx, "settings").unwrap().rect.center();
        for start in [pos2(18., 16.), settings, max] {
            run(pointer(start, true));
            let out = run(vec![Event::PointerMoved(center)]);
            assert!(!has_command(&out, ViewportCommand::StartDrag));
            let released = run(pointer(center, false));
            assert!(!has_command(
                &released,
                ViewportCommand::Maximized(!maximized)
            ));
        }
        for (pos, cmd) in [
            (max - step, ViewportCommand::Minimized(true)),
            (max, ViewportCommand::Maximized(!maximized)),
            (max + step, ViewportCommand::Close),
        ] {
            run(pointer(pos, true));
            let out = run(pointer(pos, false));
            assert!(has_command(&out, cmd));
            assert!(!has_command(&out, ViewportCommand::StartDrag));
        }
    }
}

fn window_actions(out: &FullOutput) -> Vec<ViewportCommand> {
    out.viewport_output[&ViewportId::ROOT]
        .commands
        .iter()
        .filter(|cmd| {
            matches!(
                cmd,
                ViewportCommand::Maximized(_)
                    | ViewportCommand::Minimized(_)
                    | ViewportCommand::Close
                    | ViewportCommand::BeginResize(_)
                    | ViewportCommand::StartDrag
            )
        })
        .cloned()
        .collect()
}

#[test]
fn settings_stays_open_while_maximize_highlights_and_toggles_once_on_release() {
    for (mode, dpi) in [
        (Mode::Client, 1.),
        (Mode::Client, 1.5),
        (Mode::Subclass(0), 1.),
        (Mode::Subclass(0), 1.5),
    ] {
        let ctx = Context::default();
        let mut studio = custom_window();
        studio.window_frame = mode;
        let draw = |studio: &mut Studio, events, maximized| {
            // Leave the caption controls exposed beside the full Settings window.
            let size = if maximized {
                vec2(1360., 850.)
            } else {
                vec2(1200., 760.)
            };
            frame_at(&ctx, studio, events, maximized, size, dpi)
        };
        draw(&mut studio, vec![], false);
        let settings = control(&ctx, "settings").unwrap().rect.center();
        draw(&mut studio, pointer(settings, true), false);
        draw(&mut studio, pointer(settings, false), false);
        assert!(studio.settings.open);
        ctx.global_style_mut(|style| style.interaction.tooltip_delay = 0.);
        for maximized in [false, true] {
            let mut run = |events| draw(&mut studio, events, maximized);
            run(vec![]);
            let ready = run(vec![]);
            assert_eq!(ready.pixels_per_point, dpi);
            assert!(ctx.input(|i| i.focused));
            assert!(has_text(&ready, "General"));
            let area = || ctx.memory(|m| m.area_rect(Id::new("preferences"))).unwrap();
            let settings_rect = area();
            let maximize = control(&ctx, "Maximize").unwrap();
            let button = maximize.rect;
            let pos = button.center();
            assert!(!settings_rect.contains(pos));
            assert_eq!(ctx.layer_id_at(pos), Some(maximize.layer_id));
            assert!(window_actions(&run(vec![Event::PointerMoved(pos)])).is_empty());
            assert!(window_actions(&run(vec![])).is_empty());
            let hover = run(vec![]);
            assert!(window_actions(&hover).is_empty());
            let fill = Theme::default().color(State::Hover);
            assert!(
                hover
                    .shapes
                    .iter()
                    .any(|s| matches!(&s.shape, Shape::Rect(r)
                if r.rect == button && r.fill == fill))
            );
            assert!(!has_text(
                &hover,
                if maximized { "Restore" } else { "Maximize" }
            ));
            assert!(!Popup::is_any_open(&ctx));
            let pressed = run(pointer(pos, true));
            assert!(window_actions(&pressed).is_empty());
            assert!(
                control(&ctx, "Maximize")
                    .unwrap()
                    .is_pointer_button_down_on()
            );
            let released = run(pointer(pos, false));
            assert_eq!(
                window_actions(&released),
                [ViewportCommand::Maximized(!maximized)]
            );
            assert!(window_actions(&run(vec![])).is_empty());
            assert!(studio.settings.open && studio.draft.dirty);
            assert_eq!(area(), settings_rect);
        }
    }
}

#[test]
fn native_frame_keeps_settings_and_title_without_duplicate_caption_controls() {
    for maximized in [false, true] {
        let ctx = Context::default();
        ctx.enable_accesskit();
        let mut studio = custom_window();
        studio.window_frame = Mode::Native;
        studio.desktop.titlebar.settings_left = false;
        studio.settings.open = true;
        frame(&ctx, &mut studio, vec![], maximized);
        let out = frame(&ctx, &mut studio, vec![], maximized);
        assert!(has_command(
            &out,
            ViewportCommand::Title("Velto · Project.veltopack *".into())
        ));
        assert!(has_text(&out, "Project.veltopack"));
        assert!(has_unsaved_dot(&out, false));
        let slot = control(&ctx, "unsaved").unwrap().rect;
        let project = control(&ctx, "project").unwrap();
        assert_eq!(project.sense, Sense::hover());
        assert_eq!(slot.left(), project.rect.right());
        assert!(slot.right() < control(&ctx, "settings").unwrap().rect.left());
        assert!(has_text(&out, "General") && control(&ctx, "settings").is_some());
        for key in ["caption", "Minimize", "Maximize", "Restore"] {
            assert!(control(&ctx, key).is_none());
        }
        assert!(window_actions(&out).is_empty());
    }
}

#[test]
fn a_close_request_guards_either_unsaved_source_or_package() {
    for (draft, package) in [(false, false), (true, false), (false, true), (true, true)] {
        let ctx = Context::default();
        let mut studio = Studio::default();
        studio.draft.dirty = draft;
        studio.collection.package = json!({"dirty":package});
        let mut input = RawInput::default();
        input
            .viewports
            .entry(ViewportId::ROOT)
            .or_default()
            .events
            .push(ViewportEvent::Close);
        let mut out = ctx.run_ui(input, |ui| {
            assert!(!studio.close_prompt(ui.ctx(), "project.velto", 7));
        });
        out.textures_delta.clear();
        assert_eq!(
            has_command(&out, ViewportCommand::CancelClose),
            draft || package
        );
        assert_eq!(confirming_close(&ctx), draft || package);
        assert_eq!(studio.draft.dirty, draft);
        assert_eq!(studio.collection.package["dirty"], package);
    }
}
