use super::*;

#[test]
fn spans_keep_utf8_comments_escapes_and_recover_on_the_next_line() {
    use Kind::*;
    let text = concat!(
        "\u{feff}title \"É // 🎹 \\\"end\\\" \\\\ pad\"//keep\r\n",
        "track tempo \"unfinished // still quoted\r\n",
        "  note 1:2.5 F#3+A3 .25 96 id id//tail\r\n",
        "  gain -3.5\nend\n",
    );
    let spans: Vec<_> = tokens(text)
        .map(|t| (t.kind, &text[t.start..t.end]))
        .collect();
    assert_eq!(
        spans,
        [
            (Keyword, "title"),
            (String, "\"É // 🎹 \\\"end\\\" \\\\ pad\""),
            (Comment, "//keep"),
            (Keyword, "track"),
            (Identifier, "tempo"),
            (String, "\"unfinished // still quoted"),
            (Keyword, "note"),
            (Number, "1:2.5"),
            (Number, "F#3+A3"),
            (Number, ".25"),
            (Number, "96"),
            (Keyword, "id"),
            (Identifier, "id"),
            (Comment, "//tail"),
            (Keyword, "gain"),
            (Number, "-3.5"),
            (Keyword, "end"),
        ]
    );
    let mut decoded = std::string::String::new();
    let (raw, result) = quoted(spans[1].1, |c| decoded.push(c));
    assert_eq!(raw, spans[1].1);
    assert_eq!(result, Ok(()));
    assert_eq!(decoded, "É // 🎹 \"end\" \\ pad");
    for invalid in ["\"bad\\q\"", "\"unfinished", "\"a\"b", "\"  \"", "unquoted"] {
        assert!(quoted(invalid, |_| {}).1.is_err());
    }
}

#[test]
fn completion_and_hover_follow_context_and_forward_ids_without_editing() {
    let text = "\u{feff}// 🎹\r\ntrack keys \"Keys\"\r\n  clip lead 1:1 ri\r\nend\r\npattern ripple 2\r\n  no\r\nend\r\n";
    let end = text.find("ri\r").unwrap() + 2;
    let items = complete(text, end);
    assert_eq!(
        items,
        [Completion {
            start: end - 2,
            end,
            text: "ripple".into()
        }]
    );
    let full = text.replacen("ri\r", "ripple\r", 1);
    let info = hover(&full, end).unwrap();
    assert_eq!(info.declaration_line, Some(5));
    assert_eq!(&full[info.start..info.end], "ripple");
    assert!(info.signature.starts_with("clip "));
    let ambiguous = format!("{full}pattern ripple 1\nend\n");
    assert_eq!(hover(&ambiguous, end).unwrap().declaration_line, None);
    assert_eq!(
        complete(text, text.find("no\r").unwrap() + 2)[0].text,
        "note"
    );
    assert!(complete("track t \"Keys\"\nno", 17).is_empty());
    for field in ["title \"te", "// te", "track 🎹"] {
        assert!(complete(field, field.len()).is_empty());
    }
    assert!(hover(text, text.find('🎹').unwrap() + 1).is_none());
    assert!(hover(text, text.find("Keys").unwrap()).is_none());
    assert!(complete(text, usize::MAX).is_empty());
}

#[test]
fn mix_snapshots_offer_project_and_track_commands_and_resolve_saved_ids() {
    let source = "track keys \"Keys\"\n  mix_uid strip\nend\nmix_snapshot room 1 \"A\"\nmix_track room keys strip -6 0 false false";
    let row = source.rfind("mix_track").unwrap();
    for (id, line) in [("room", 4), ("keys", 1), ("strip", 2)] {
        let offset = row + source[row..].find(id).unwrap();
        let info = hover(source, offset).unwrap();
        assert_eq!(info.declaration_line, Some(line));
        assert!(info.signature.starts_with("mix_track "));
        let prefix = &source[..offset + 1];
        assert_eq!(complete(prefix, prefix.len())[0].text, id);
    }
    let commands = |prefix: &str| {
        complete(prefix, prefix.len())
            .into_iter()
            .map(|item| item.text)
            .collect::<Vec<_>>()
    };
    assert_eq!(commands("mix_"), ["mix_snapshot", "mix_track"]);
    assert_eq!(commands("track keys \"Keys\"\nmix_"), ["mix_uid"]);
}

#[test]
fn oversized_lines_and_dense_drafts_have_bounded_spans() {
    let line = format!("{}\nfinish", "t".repeat(MAX_LINE + 1));
    let spans: Vec<_> = tokens(&line).collect();
    assert_eq!(spans.len(), 1);
    assert_eq!(&line[spans[0].start..spans[0].end], "finish");
    assert_eq!(tokens(&"end\n".repeat(MAX_TOKENS + 1)).count(), MAX_TOKENS);
    assert_eq!(tokens(&"a".repeat(LIVE_BYTES + 1)).count(), 0);
}

#[test]
fn track_group_assistance_resolves_each_forward_member() {
    let text = "track_group pair active gain,pan left right\ntrack left \"L\"\nend\ntrack right \"R\"\nend\nfinish";
    for (name, line) in [("left", 2), ("right", 4)] {
        let start = text.find(name).unwrap();
        let hint = hover(text, start).unwrap();
        assert_eq!(hint.declaration_line, Some(line));
        assert!(hint.signature.starts_with("track_group "));
        let partial = text.replacen(name, &name[..1], 1);
        assert!(complete(&partial, start + 1).iter().any(|c| c.text == name));
    }
    assert!(
        complete("track_g", 7)
            .iter()
            .any(|c| c.text == "track_group")
    );
}

#[test]
fn modulation_and_vca_source_commands_resolve_forward_members() {
    let text = "vca g \"Kit\" 0 active live\nmember keys\nend\ntrack keys \"Keys\"\nend\nfinish";
    let start = text.find("keys").unwrap();
    assert_eq!(hover(text, start).unwrap().declaration_line, Some(4));
    for (prefix, expected) in [
        ("vc", "vca"),
        ("mod", "modulation"),
        ("vca g \"Kit\" 0 active live\nme", "member"),
    ] {
        assert!(
            complete(prefix, prefix.len())
                .iter()
                .any(|c| c.text == expected)
        );
    }
}

#[test]
fn frozen_media_assistance_keeps_the_source_but_disallows_a_version_suffix() {
    let source = "media take \"a.wav\" 4\ntrack t \"Keys\"\nfrozen_media_clip a 1:1 take 0 2 uid saved muted true\nend";
    let media = source.rfind("take").unwrap();
    let hint = hover(source, media).unwrap();
    assert_eq!(hint.declaration_line, Some(1));
    assert!(hint.signature.starts_with("frozen_media_clip "));
    assert!(!hint.signature.contains("version"));
    let partial = &source[..media + 2];
    assert!(
        complete(partial, partial.len())
            .iter()
            .any(|c| c.text == "take")
    );
    let keys: Vec<_> = tokens(source)
        .filter(|t| t.kind == Kind::Keyword)
        .map(|t| &source[t.start..t.end])
        .collect();
    assert!(keys.contains(&"frozen_media_clip"));
    assert!(keys.contains(&"uid"));
    assert!(keys.contains(&"muted"));
}
