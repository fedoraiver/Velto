use super::*;
use crate::preferences::Desktop;
use velto_protocol::{Document, source::Kind};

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
