use super::*;
use crate::preferences::Desktop;
use velto_protocol::{Document, source::Kind};

#[test]
fn source_zoom_changes_only_the_raw_galley_and_keeps_the_draft_selection() {
    use crate::zoom::{self, Command};

    let doc = Document {
        file: "simulated".into(),
        revision: 21,
        source: "// Étude 🎹\r\ntrack lead \"Keys\"\r\nend\r\n".into(),
        project: None,
        error: None,
    };
    let mut draft = Draft {
        raw: true,
        ..Default::default()
    };
    draft.update(&doc);
    draft.text.push_str("// local edit\r\n");
    draft.edited(&doc);
    draft.jump = Some(("track", "lead".into()));
    let original = draft.text.clone();
    let version = draft.language.version;
    draft.language.checked = Some(version);
    let theme = Theme {
        interface_animations: false,
        ..Default::default()
    };
    let ctx = Context::default();
    let interface_zoom = ctx.zoom_factor();
    let frame = |draft: &mut Draft, detached: bool, mut action: Option<Command>| {
        let mut out = ctx.run_ui(RawInput::default(), |ui| {
            if let Some(action) = action.take() {
                zoom::queue(ui.ctx(), "source", action);
            }
            let mono = TextStyle::Monospace.resolve(ui.style());
            ui.push_id(("dock", detached), |ui| {
                assert!(draft.draw(ui, &doc, false, &theme).is_none());
            });
            assert_eq!(TextStyle::Monospace.resolve(ui.style()), mono);
        });
        out.textures_delta.clear();
        let size = |label: &str| {
            out.shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text() == label => Some(t.galley.size()),
                    _ => None,
                })
                .unwrap()
        };
        let id = draft.language.editor.unwrap();
        let state = TextEdit::load_state(&ctx, id).unwrap();
        let selection = state.cursor.char_range().unwrap();
        assert_eq!(selection.slice_str(&draft.text), "track lead \"Keys\"");
        assert_eq!(
            draft.local_source(),
            Some((doc.revision, original.as_str()))
        );
        assert_eq!(draft.language.version, version);
        assert!(draft.language_request().is_none());
        assert_eq!(ctx.zoom_factor(), interface_zoom);
        (size(&original), size("Raw source"), selection)
    };
    let (base, header, selection) = frame(&mut draft, false, None);
    let enlarged = frame(&mut draft, false, Some(Command::In));
    assert!(enlarged.0.y > base.y);
    assert_eq!((enlarged.1, enlarged.2), (header, selection));
    assert_eq!(frame(&mut draft, true, None), enlarged);
    let reset = frame(&mut draft, true, Some(Command::Reset));
    assert_eq!(reset, (base, header, selection));
    let reduced = frame(&mut draft, true, Some(Command::Out));
    assert!(reduced.0.y < base.y);
    assert_eq!((reduced.1, reduced.2), (header, selection));
}

#[test]
fn macos_editor_source_command_wheel_and_pinch_respect_cleared_gestures() {
    let ctx = Context::default();
    let mut desktop = Desktop::default();
    desktop.theme.base.interface_animations = false;
    let mut draft = Draft::default();
    let mut frame = |d: &Desktop, events| {
        let mut size = 0.;
        ctx.run_ui(
            RawInput {
                events,
                ..Default::default()
            },
            |ui| {
                crate::zoom_bindings::prepare(ui.ctx(), d);
                size = draft.source_font(ui, &d.theme.base).size;
            },
        )
        .drop_without_applying_deltas();
        size
    };
    let pointer = Event::PointerMoved(pos2(80., 80.));
    let initial = frame(&desktop, vec![pointer.clone()]);
    let wheel = Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: vec2(0., 32.),
        phase: TouchPhase::Move,
        modifiers: Modifiers::MAC_CMD | Modifiers::COMMAND,
    };
    let larger = frame(&desktop, vec![pointer.clone(), wheel.clone()]);
    assert!(larger > initial);
    let pinched = frame(&desktop, vec![pointer.clone(), Event::Zoom(1.1)]);
    assert!(pinched > larger);
    desktop.zoom_bindings.clear();
    let restored = Desktop::load(json!(desktop)).unwrap();
    assert_eq!(
        frame(&restored, vec![pointer, wheel, Event::Zoom(1.1)]),
        pinched
    );
    assert_eq!(ctx.zoom_factor(), 1.);
}

#[test]
fn source_syntax_round_trip_preserves_colors_bindings_and_text() {
    let desktop = Desktop::load(json!({"keys":[],"theme":{"source_syntax":{
        "keyword":[9,1,1,255], "identifier":[9,2,2,255], "number":[9,3,3,255],
        "string":[9,4,4,255], "comment":[9,5,5,255]
    }}}))
    .unwrap();
    let saved = serde_json::to_value(&desktop).unwrap();
    assert_eq!(saved["keys"], json!([]));
    let restored = Desktop::load(saved).unwrap();
    let theme = restored.theme.base;
    assert_eq!(theme.source_syntax, desktop.theme.base.source_syntax);
    let text = "\u{feff}track lead \"Étude // 🎹\"// keep\r\n  gain -1.5  \r\nend\r\n";
    let tokens = source::tokens(text).collect::<Vec<_>>();
    let diagnostic = Diagnostic::new(text, 2, "Test diagnostic".into());
    let job = highlighted(
        text,
        &tokens,
        &theme,
        &FontId::monospace(13.),
        Some(&diagnostic),
    );
    assert_eq!(job.text.as_bytes(), text.as_bytes());
    for t in tokens {
        let c = match t.kind {
            Kind::Keyword => 1,
            Kind::Identifier => 2,
            Kind::Number => 3,
            Kind::String => 4,
            Kind::Comment => 5,
        };
        let section = job
            .sections
            .iter()
            .find(|s| s.byte_range.contains(&egui::text::ByteIndex(t.start)))
            .unwrap();
        assert_eq!(section.format.color, Color32::from_rgb(9, c, c));
        assert_eq!(
            section.format.underline.width > 0.,
            (diagnostic.start..diagnostic.end).contains(&t.start)
        );
    }
    let inherited = Desktop::load(json!({"theme":{"accent":[5,6,7,255]}})).unwrap();
    assert_eq!(
        inherited.theme.source_color(Kind::Keyword),
        Color32::from_rgb(5, 6, 7)
    );
    let dense = "end\n".repeat(source::MAX_TOKENS + 1);
    let tokens: Vec<_> = source::tokens(&dense).collect();
    let job = highlighted(&dense, &tokens, &theme, &FontId::monospace(13.), None);
    assert_eq!(job.text, dense);
    assert_eq!(job.sections.last().unwrap().format.color, theme.text);
}

#[test]
fn source_completion_is_one_local_undo_step_with_a_unicode_prefix() {
    let before = "\u{feff}// 🎹\r\npattern pulse 1\r\n    st  // keep\r\nend\r\n";
    let mut text = before.to_owned();
    let end = before.find("st  ").unwrap() + 2;
    let cursor = CCursorRange::one(CCursor::new(before[..end].chars().count()));
    let item = source::complete(before, end).remove(0);
    let mut state = text_edit::TextEditState::default();
    accept(&mut state, &mut text, cursor, item);
    assert_eq!(text, before.replace("st  ", "step  "));
    let range = state.cursor.char_range().unwrap();
    assert_eq!(range.primary.index, cursor.primary.index + 2);
    let after = (range, text);
    let mut history = state.undoer();
    let original = history.undo(&after).unwrap().clone();
    assert_eq!(original, (cursor, before.to_owned()));
    assert_eq!(history.redo(&original), Some(&after));
}

#[test]
fn raw_diagnostics_coalesce_and_ignore_stale_results() {
    let doc = Document {
        file: "simulated".into(),
        revision: 21,
        source: "velto 1\r\n".into(),
        project: None,
        error: None,
    };
    let ctx = Context::default();
    let mut draft = Draft {
        raw: true,
        ..Default::default()
    };
    draft.update(&doc);
    ctx.run_ui(RawInput::default(), |ui| {
        assert!(draft.draw(ui, &doc, false, &Theme::default()).is_none());
    })
    .drop_without_applying_deltas();
    draft.language.changed_at = None;
    let (first, open) = draft.language_request().unwrap();
    assert_eq!(open["method"], "open");
    assert_eq!(open["source"], doc.source);
    assert!(draft.language_request().is_none());
    draft.text.push_str("title \"unfinished");
    draft.edited(&doc);
    draft.language.changed_at = None;
    assert!(draft.language_request().is_none());
    let reply = |version| {
        json!({"ok":true,"result":{"version":version,
        "diagnostics":[{"line":2,"start":9,"end":14,"message":"Missing closing double quote."}]}})
    };
    draft.language_reply(first, reply(first));
    assert!(draft.language.diagnostic.is_none());
    let (second, request) = draft.language_request().unwrap();
    assert_eq!(request["source"], draft.text);
    draft.language_reply(second, reply(second));
    assert_eq!(draft.language.diagnostic.as_ref().unwrap().line, 2);
    assert!(draft.language_request().is_none());
    assert!(draft.dirty);
    assert_eq!(draft.base, 21);
    draft.text.push('"');
    draft.edited(&doc);
    assert!(draft.language.diagnostic.is_none());
    draft.language.changed_at = None;
    let (third, change) = draft.language_request().unwrap();
    assert_eq!(change["method"], "change");
    draft.language_reply(third, reply(first));
    assert!(draft.language.diagnostic.is_none());
    draft.text = " ".repeat(source::LIVE_BYTES + 1);
    draft.edited(&doc);
    draft.language.changed_at = None;
    assert!(draft.language_request().is_none());
    draft.reset(&doc);
    assert!(!draft.dirty);
    assert_eq!(draft.text, doc.source);
}
