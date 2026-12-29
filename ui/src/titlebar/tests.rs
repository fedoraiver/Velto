use super::*;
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

fn frame(ctx: &Context, studio: &Studio, events: Vec<Event>, maximized: bool) -> FullOutput {
    let mut input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1024., 600.))),
        focused: true,
        events,
        ..Default::default()
    };
    input
        .viewports
        .entry(ViewportId::ROOT)
        .or_default()
        .maximized = Some(maximized);
    let mut out = ctx.run_ui(input, |ui| {
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(1024., 32.));
        let mut bar = layout::child(
            ui,
            rect,
            Id::new("header"),
            Layout::left_to_right(Align::Center),
        );
        studio.draw_titlebar(
            &mut bar,
            Some(Caption {
                name: "Project",
                path: "project.velto",
                dirty: true,
            }),
            true,
        );
    });
    out.textures_delta.clear();
    out
}

fn has_text(out: &FullOutput, label: &str) -> bool {
    out.shapes
        .iter()
        .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == label))
}

fn has_command(out: &FullOutput, cmd: ViewportCommand) -> bool {
    out.viewport_output[&ViewportId::ROOT]
        .commands
        .contains(&cmd)
}

#[test]
fn titlebar_preferences_round_trip_without_restoring_empty_bindings() {
    let desktop = crate::Desktop::load(json!({
        "titlebar": {
            "height": 44, "button_width": 48, "wordmark": false, "settings_left": true,
            "compact_menu": true, "background": [3, 4, 5, 255], "text": [80, 90, 100, 255]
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
    assert!(prefs.compact_menu && prefs.settings_left && !prefs.wordmark);
}

#[test]
fn narrow_and_wide_layouts_reserve_the_caption_and_resize_edges() {
    let ctx = Context::default();
    let mut output = ctx.run_ui(RawInput::default(), |ui| {
        for width in [390., 540., 780., 1360.] {
            for zh in [false, true] {
                for left in [false, true] {
                    let mut prefs = Preferences::default();
                    prefs.settings_left = left;
                    let theme = Theme::default();
                    let rect = Rect::from_min_size(Pos2::ZERO, vec2(width, prefs.height(&theme)));
                    let bar = layout::child(
                        ui,
                        rect,
                        Id::new((width as u32, zh, left)),
                        Layout::left_to_right(Align::Center),
                    );
                    let menus = Geometry::menu_width(&bar, &theme, zh, true);
                    let g = Geometry::new(
                        &bar,
                        &theme,
                        &prefs,
                        zh,
                        true,
                        Some(menus),
                        Some("Build mismatch"),
                    );
                    let caption = g.caption(rect.center().x, 10_000.);
                    assert!(caption.width() > 20.);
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
    let mut caption = Caption {
        name: "Project",
        path: "project.velto",
        dirty: false,
    };
    assert_eq!(caption.window_title(), "Velto · Project");
    caption.dirty = true;
    assert_eq!(caption.window_title(), "Velto · Project *");
}

#[test]
fn compact_header_elides_the_package_name_but_not_its_unsaved_state() {
    let ctx = Context::default();
    let mut studio = Studio::default();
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
fn version_popup_keeps_build_details_out_of_the_window_title_and_suspends_snap() {
    let ctx = Context::default();
    let mut engine = velto_protocol::build_info();
    engine["id"] = "other".into();
    engine["commit"] = "engine-commit".into();
    let studio = Studio {
        engine_build: Some(engine),
        ..Default::default()
    };
    let run = |events| frame(&ctx, &studio, events, false);
    let out = run(vec![]);
    assert!(has_command(
        &out,
        ViewportCommand::Title("Velto · Project *".into())
    ));
    assert!(has_text(&out, "Build mismatch"));
    assert!(!has_text(&out, "engine-commit"));
    assert!(hit_regions(&ctx).is_some());
    let logo = pos2(18., 16.);
    run(pointer(logo, true));
    run(pointer(logo, false));
    let details = run(vec![]);
    assert!(has_text(&details, "engine-commit"));
    assert!(has_text(
        &details,
        velto_protocol::build_info()["built_at"].as_str().unwrap()
    ));
    assert!(hit_regions(&ctx).is_none());
}

#[test]
fn drag_double_click_and_window_buttons_have_separate_targets() {
    for maximized in [false, true] {
        let ctx = Context::default();
        let studio = Studio::default();
        let run = |events| frame(&ctx, &studio, events, maximized);
        run(vec![]);
        let regions = hit_regions(&ctx).unwrap();
        let center = regions.drag.center();
        let click = |pos| {
            run(pointer(pos, true));
            run(pointer(pos, false))
        };
        click(center);
        assert!(has_command(
            &click(center),
            ViewportCommand::Maximized(!maximized)
        ));
        run(pointer(center, true));
        assert!(has_command(
            &run(vec![Event::PointerMoved(center + vec2(24., 0.))]),
            ViewportCommand::StartDrag
        ));
        run(pointer(center + vec2(24., 0.), false));
        let max = regions.maximize.center();
        let step = vec2(regions.maximize.width(), 0.);
        for start in [
            pos2(18., 16.),
            regions.drag.right_center() + vec2(10., 0.),
            max,
        ] {
            run(pointer(start, true));
            let out = run(vec![Event::PointerMoved(center)]);
            assert!(!has_command(&out, ViewportCommand::StartDrag));
            run(pointer(center, false));
        }
        for (pos, cmd) in [
            (max - step, ViewportCommand::Minimized(true)),
            (max, ViewportCommand::Maximized(!maximized)),
            (max + step, ViewportCommand::Close),
        ] {
            let out = click(pos);
            assert!(has_command(&out, cmd));
            assert!(!has_command(&out, ViewportCommand::StartDrag));
        }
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

fn click_close_prompt(studio: &mut Studio, label: &str) -> (FullOutput, Option<Action>) {
    let ctx = Context::default();
    let doc = Document {
        file: "project.velto".into(),
        revision: 7,
        source: String::new(),
        error: None,
        project: None,
    };
    let mut run = |requested: bool, events| {
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 600.))),
            focused: true,
            events,
            ..Default::default()
        };
        if requested {
            input
                .viewports
                .entry(ViewportId::ROOT)
                .or_default()
                .events
                .push(ViewportEvent::Close);
        }
        let mut action = None;
        let mut out = ctx.run_ui(input, |ui| {
            let mut bar = layout::child(
                ui,
                Rect::from_min_size(Pos2::ZERO, vec2(900., 32.)),
                Id::new("header"),
                Layout::left_to_right(Align::Center),
            );
            action = studio.header(&mut bar, &doc).or(action);
        });
        out.textures_delta.clear();
        (out, action)
    };
    let (request, _) = run(true, vec![]);
    assert!(has_command(&request, ViewportCommand::CancelClose));
    run(false, vec![]);
    let (prompt, _) = run(false, vec![]);
    let pos = prompt
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            Shape::Text(t) if t.galley.text() == label => {
                Some(t.pos + t.galley.rect.center().to_vec2())
            }
            _ => None,
        })
        .expect("Missing close prompt button");
    run(false, pointer(pos, true));
    let click = run(false, pointer(pos, false));
    assert_eq!(confirming_close(&ctx), label == "Close without saving");
    click
}

#[test]
fn returning_to_save_keeps_the_managed_session_and_reviews_the_draft_first() {
    for (draft, package) in [(true, false), (false, true), (true, true)] {
        let mut studio = Studio::default();
        studio.draft.dirty = draft;
        if package {
            studio.collection.package = json!({"path": "project.veltopack", "dirty": true});
        }
        let before = studio.collection.package.clone();
        let (out, action) = click_close_prompt(&mut studio, "Return to save");
        assert!(!has_command(&out, ViewportCommand::Close));
        assert!(!studio.collection.pending);
        assert_eq!(studio.collection.package, before);
        assert_eq!(studio.draft.dirty, draft);
        if draft {
            assert_eq!(action, Some(Action::Source));
            assert_eq!(studio.file_action, None);
        } else {
            assert_eq!(action, None);
            assert_eq!(studio.file_action, Some(Action::Collect));
            assert_eq!(studio.file_revision, 7);
            assert_eq!(studio.file_path, "project.veltopack");
        }
    }
}

#[test]
fn closing_without_saving_only_requests_viewport_close() {
    let mut studio = Studio::default();
    studio.draft.dirty = true;
    let (out, action) = click_close_prompt(&mut studio, "Close without saving");
    assert!(has_command(&out, ViewportCommand::Close));
    assert!(studio.draft.dirty);
    assert_eq!(action, None);
    assert_eq!(studio.file_action, None);
}
