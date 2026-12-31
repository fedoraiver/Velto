//! Exercise the real window using an isolated egui context and in-memory values.
use super::*;

struct Window {
    ctx: Context,
    settings: Preferences,
    desktop: Desktop,
    extensions: Extensions,
    size: Vec2,
    connected: bool,
}

impl Default for Window {
    fn default() -> Self {
        let ctx = Context::default();
        let mut desktop = Desktop::default();
        desktop.theme.base.interface_animations = false;
        desktop.theme.apply(&ctx);
        Self {
            ctx,
            settings: Preferences {
                open: true,
                ..Default::default()
            },
            desktop,
            extensions: Extensions::default(),
            size: vec2(1220., 840.),
            connected: false,
        }
    }
}

impl Window {
    fn frame(&mut self, events: Vec<Event>) -> FullOutput {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            events,
            ..Default::default()
        };
        let mut output = self.ctx.run_ui(input, |ui| {
            let command = self.settings.draw(
                ui.ctx(),
                &mut self.desktop,
                &mut self.extensions,
                &Default::default(),
                None,
                self.connected,
            );
            assert!(command.is_none(), "Navigation sent {command:?}");
        });
        output.textures_delta.clear();
        output
    }

    fn settle(&mut self) -> FullOutput {
        for _ in 0..5 {
            self.frame(vec![]);
        }
        self.frame(vec![])
    }

    fn click(&mut self, label: &str) {
        let pos = position(&self.settle(), label).unwrap_or_else(|| panic!("Missing {label}"));
        for pressed in [true, false] {
            self.frame(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    pressed,
                    button: PointerButton::Primary,
                    modifiers: Modifiers::NONE,
                },
            ]);
        }
    }

    fn search(&mut self, text: &str) {
        self.settings.focus_search();
        self.settle();
        assert!(self.ctx.memory(|m| m.has_focus(search_id())));
        self.frame(vec![Event::Text(text.to_owned())]);
        assert_eq!(self.settings.navigation.query, text);
    }
}

fn position(output: &FullOutput, label: &str) -> Option<Pos2> {
    output.shapes.iter().find_map(|s| match &s.shape {
        Shape::Text(text) if text.galley.text() == label => {
            let pos = text.pos + text.galley.rect.center().to_vec2();
            s.clip_rect.shrink(2.).contains(pos).then_some(pos)
        }
        _ => None,
    })
}

#[test]
fn every_page_has_one_group_and_both_input_destinations_share_it() {
    let ordered: Vec<_> = GROUPS
        .iter()
        .flat_map(|(_, ids)| ids.iter().copied())
        .collect();
    assert_eq!(ordered, PAGES.iter().map(|&(id, _)| id).collect::<Vec<_>>());
    for name in PAGES.iter().map(|p| p.1).chain(GROUPS.iter().map(|g| g.0)) {
        assert_ne!(tr(true, name), name);
    }
    assert_eq!(page_name(MOUSE), page_name(KEYBOARD));
    assert_eq!(group_name(MOUSE), group_name(KEYBOARD));
}

#[test]
fn settings_search_owns_paste_and_ime_without_running_the_previous_page() {
    let mut w = Window::default();
    w.settings.page = 5;
    w.extensions.registry.push(json!({
        "kind":"script", "name":"Local action", "id":"user.local",
        "trusted":true, "enabled":true, "shortcut":"ctrl+alt+f11"
    }));
    w.settings.pending_backups.keep = 27;
    let before = w.desktop.clone();
    w.settings.focus_search();
    w.settle();
    w.frame(vec![Event::Paste("audio ".into())]);
    assert_eq!(w.settings.navigation.query, "audio ");
    w.frame(vec![Event::Ime(ImeEvent::Preedit {
        text: "buffer".into(),
        active_range_chars: None,
    })]);
    assert!(w.settings.navigation.composing);
    assert!(!w.settings.search_can_clear(search_id()));
    let term = tr(true, "Latency");
    w.frame(vec![Event::Ime(ImeEvent::Commit(term.clone()))]);
    assert_eq!(w.settings.navigation.query, format!("audio {term}"));
    assert!(w.settings.search_can_clear(search_id()));
    assert!(position(&w.settle(), "Buffer size").is_some());
    assert!(w.extensions.pending.is_none());
    assert!(w.desktop == before);
    assert_eq!(w.settings.pending_backups.keep, 27);
}

#[test]
fn settings_search_links_open_editors_without_discovery_or_configuration() {
    for (query, page, label) in [
        ("buffer", AUDIO_DEVICES, "Buffer size"),
        ("Discover plug-ins", 7, "Discover plug-ins"),
        ("Zoom and pan gestures", MOUSE, "Effective gestures"),
    ] {
        let mut w = Window {
            connected: true,
            ..Default::default()
        };
        let before = w.desktop.clone();
        w.search(query);
        w.click("Go to setting");
        assert_eq!(w.settings.page, page);
        assert!(position(&w.settle(), label).is_some(), "{query}");
        assert!(w.desktop == before);
        assert!(w.extensions.pending.is_none());
    }
}

#[test]
fn settings_search_preserves_backup_edits_until_explicit_discard() {
    let mut w = Window::default();
    let saved = w.settings.backups;
    w.settings.pending_backups.keep = 29;
    w.search("Copies per project");
    w.click("Go to setting");
    assert_eq!(w.settings.page, HISTORY_SETTINGS);
    w.click("Back to results");
    assert_eq!(w.settings.pending_backups.keep, 29);
    assert_eq!(w.settings.backups, saved);
    w.click("Go to setting");
    w.click("Discard backup changes");
    assert_eq!(w.settings.pending_backups, saved);
    assert!(!w.settings.has_draft(&w.desktop));
}

#[test]
fn shortcuts_open_search_and_a_link_expands_the_original_editor() {
    let mut w = Window::default();
    w.settings.open = false;
    let original = w.desktop.clone();
    w.search("Title bar");
    w.click("Go to setting");
    assert_eq!(w.settings.page, 1);
    assert!(position(&w.settle(), "Window button width").is_some());
    w.click("Back to results");
    assert!(w.settings.navigation.results());
    assert_eq!(w.settings.navigation.query, "Title bar");
    assert!(w.settings.clear_search());
    assert!(!w.settings.clear_search());
    assert!(w.desktop == original);
}

#[test]
fn collaboration_link_selects_the_requested_tab() {
    let mut w = Window::default();
    w.search("Git snapshots");
    w.click("Go to setting");
    assert_eq!(w.settings.page, 10);
    let (doc, status) = crate::arrangement::tests::document();
    let mut commands = Vec::new();
    let mut output = w.ctx.run_ui(RawInput::default(), |ui| {
        commands.extend(w.settings.draw(
            ui.ctx(),
            &mut w.desktop,
            &mut w.extensions,
            &status,
            Some(&doc),
            true,
        ));
    });
    output.textures_delta.clear();
    assert_eq!(commands, [json!({"op":"list_commits"})]);
}

#[test]
fn return_restores_the_scrolled_results_and_the_fixed_search_field() {
    let mut w = Window::default();
    w.search("Appearance");
    let before = w.settle();
    let fixed = position(&before, "Only modified").unwrap();
    let first = position(&before, "Go to setting").unwrap();
    w.frame(vec![
        Event::PointerMoved(first),
        Event::MouseWheel {
            phase: TouchPhase::Move,
            unit: MouseWheelUnit::Point,
            delta: vec2(0., -220.),
            modifiers: Modifiers::NONE,
        },
    ]);
    for _ in 0..24 {
        w.frame(vec![]);
    }
    let scrolled = w.settle();
    let saved = position(&scrolled, "Go to setting").unwrap();
    assert_ne!(saved, first);
    assert_eq!(position(&scrolled, "Only modified"), Some(fixed));
    w.click("Go to setting");
    w.click("Back to results");
    assert_eq!(position(&w.settle(), "Go to setting"), Some(saved));
    assert_eq!(w.settings.navigation.query, "Appearance");
}

#[test]
fn narrow_picker_keeps_search_and_only_modified_available() {
    let mut w = Window {
        size: vec2(540., 490.),
        ..Default::default()
    };
    let initial = w.settle();
    assert!(position(&initial, "General").is_some());
    assert!(position(&initial, "Appearance").is_none());
    w.click("General");
    w.click("Appearance");
    assert_eq!(w.settings.page, 1);
    w.click("Only modified");
    assert!(w.settings.navigation.results());
    assert!(w.settings.navigation.modified);
    w.search("NoSuchSettingAnywhere");
    assert!(position(&w.settle(), "No matching settings").is_some());
    w.click("Clear filters");
    assert!(!w.settings.navigation.active());
    assert_eq!(w.settings.page, 1);
}

#[test]
fn reset_requires_confirmation_and_honors_the_selected_scope() {
    let mut w = Window::default();
    w.desktop.keys.clear();
    w.desktop.toolbar.clear();
    w.desktop.notification_seconds = 2.;
    w.desktop.sensitivity = 2.;
    w.desktop.auto_start_plugins = false;
    w.settings.pending_backups.keep = 24;
    let original = w.desktop.clone();
    w.click("Reset");
    w.click("Reset page");
    assert!(w.settings.navigation.reset.is_some());
    w.click("Cancel");
    assert!(w.settings.navigation.reset.is_none());
    assert!(w.desktop == original);
    w.click("Reset");
    w.click("Reset page");
    w.click("Confirm reset");
    let defaults = Desktop::default();
    let mut expected = original;
    expected.notification_seconds = defaults.notification_seconds;
    assert!(w.desktop == expected);
    reset::Scope::Group(KEYBOARD).apply(&mut w.desktop);
    expected.sensitivity = defaults.sensitivity;
    assert!(w.desktop == expected);
    reset::Scope::All.apply(&mut w.desktop);
    expected.auto_start_plugins = defaults.auto_start_plugins;
    expected.theme.base.interface_animations = defaults.theme.interface_animations;
    assert!(w.desktop == expected);
    assert_eq!(w.settings.pending_backups.keep, 24);
}
