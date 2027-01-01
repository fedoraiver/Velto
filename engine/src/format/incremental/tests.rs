use super::*;
use crate::format::parse_document;
use serde_json::json;

const SOURCE: &str = r#"velto 1
title "Local edit"
meter 4/4
tempo 100
bars 8
track keys "Keys"
  clip a 1:1 motif repeat 2 transpose 12
  clip b 4:1 pulse
end
pattern motif 1
  note 1:1 C4+E4 1 80 id harmony // chord
  note 1:3 G4 1 72 id tail
end // motif
pattern pulse 1
  step C3 "x..x" 66 // steps
end
finish"#;

fn compare(cache: &mut ParseCache, source: &str, temporary_id: &str) -> Parsed<Project> {
    let actual = cache.parse_document(source, temporary_id);
    let full = parse_document(source, temporary_id);
    assert_eq!(
        serde_json::to_value(&actual).unwrap(),
        serde_json::to_value(&full).unwrap()
    );
    actual.map(|(project, _)| project)
}

fn block(cache: &ParseCache, id: &str) -> Arc<Block> {
    let Data::Reusable(block) = &cache.definitions[id].data else {
        panic!("Expected a retained pattern");
    };
    Arc::clone(block)
}

#[test]
fn incremental_patterns_rebase_lines_and_invalidate_only_changed_inputs() {
    let mut cache = ParseCache::default();
    let source = format!("\u{feff}{}\r\n", SOURCE.replace('\n', "\r\n"));
    compare(&mut cache, &source, "first").unwrap();
    let motif = block(&cache, "motif");
    let pulse = block(&cache, "pulse");

    let shifted = source.replace("tempo 100", "// moved\r\ntempo 130");
    let project = compare(&mut cache, &shifted, "second").unwrap();
    assert_eq!(project.id, "second");
    assert_eq!(project.tracks[0].clips[0].pattern_line, 11);
    assert_eq!(motif.pattern.notes[0].1, 2);
    assert!(Arc::ptr_eq(&motif, &block(&cache, "motif")));
    assert!(Arc::ptr_eq(&pulse, &block(&cache, "pulse")));

    let changed = shifted.replace("C4+E4", "C4+F4");
    compare(&mut cache, &changed, "second").unwrap();
    assert!(!Arc::ptr_eq(&motif, &block(&cache, "motif")));
    assert!(Arc::ptr_eq(&pulse, &block(&cache, "pulse")));

    let meter = changed.replace("meter 4/4", "meter 3/4");
    let project = compare(&mut cache, &meter, "second").unwrap();
    assert_eq!(project.tracks[0].clips[1].length, 3.);
    assert!(!Arc::ptr_eq(&pulse, &block(&cache, "pulse")));
    compare(&mut cache, &source, "first").unwrap();
}

#[test]
fn incremental_patterns_keep_leading_rows_in_detached_blocks() {
    let source = "// prefix\r\n\r\npattern p 1\r\n  note 1:1 C4 1\r\n  step E4 \".x\"\r\nend";
    let (_, notes) = crate::format::pattern_data(source, 4).unwrap();
    assert_eq!((notes[0].1, notes[1].1), (4, 5));
}

#[test]
fn incremental_patterns_keep_last_success_and_full_diagnostics() {
    let mut cache = ParseCache::default();
    compare(&mut cache, SOURCE, "draft").unwrap();
    let motif = block(&cache, "motif");
    for (from, to) in [
        ("transpose 12", "transpose 127"),
        ("repeat 2", "repeat 9"),
        ("pulse 1", "motif 1"),
        ("pattern motif 1", "pattern motif beats 1"),
        ("end // motif", "end unexpected // motif"),
        ("id tail", "id harmony"),
        ("x..x", "x..y"),
        ("finish", "finish\nextra"),
    ] {
        let bad = SOURCE.replace(from, to);
        let error = compare(&mut cache, &bad, "draft").unwrap_err();
        assert!(error.starts_with("Line "), "{error}");
        assert!(Arc::ptr_eq(&motif, &block(&cache, "motif")));
    }
    compare(&mut cache, SOURCE, "draft").unwrap();
    assert!(Arc::ptr_eq(&motif, &block(&cache, "motif")));
}

#[test]
fn incremental_patterns_check_new_repeat_suffixes_and_changed_ids() {
    let mut cache = ParseCache::default();
    let source = SOURCE.replace("id tail", "id harmony_r2");
    compare(&mut cache, &source, "draft").unwrap();
    let longer = source.replace("repeat 2", "repeat 3");
    let error = compare(&mut cache, &longer, "draft").unwrap_err();
    assert!(error.contains("Expanded note IDs"), "{error}");
    let collision = source.replace("harmony_r2", "harmony_r1");
    let error = compare(&mut cache, &collision, "draft").unwrap_err();
    assert!(error.contains("Expanded note IDs"), "{error}");
    let oversized = SOURCE
        .replace("repeat 2", "repeat 1")
        .replace("id harmony", &format!("id {}", "a".repeat(128)));
    let error = compare(&mut cache, &oversized, "draft").unwrap_err();
    assert!(error.contains("Expanded note IDs"), "{error}");
}

#[test]
fn incremental_patterns_report_the_first_row_over_the_remaining_budget() {
    let mut cache = ParseCache::default();
    compare(&mut cache, SOURCE, "draft").unwrap();
    let (_, suffix) = SOURCE.split_once("\npattern ").unwrap();
    let source = format!("pattern {suffix}");
    for previous in [None, Some(&mut cache)] {
        let mut patterns = Patterns::new(previous);
        let mut reader = Reader::new(&source);
        assert_eq!(reader.next().unwrap(), Some("pattern"));
        let mut count = MAX_NOTES - 2;
        let error = patterns.read(&mut reader, 4, &mut count).unwrap_err();
        assert!(error.contains("100,000 notes"), "{error}");
        assert_eq!(reader.at, 3);
    }
}

#[test]
fn incremental_patterns_edit_a_repeated_chord_and_preserve_unrelated_text() {
    let mut cache = ParseCache::default();
    let source = SOURCE.replace('\n', "\r\n");
    let project = compare(&mut cache, &source, "draft").unwrap();
    let pulse = block(&cache, "pulse");
    let edit = serde_json::from_value(json!({
        "revision": 1, "action": "update", "scope": "pattern",
        "track": "keys", "clip": "a", "note_id": "keys:a:harmony_c1_r1", "velocity": 87
    }))
    .unwrap();
    let result = crate::edit::note_batch(&project, &source, &[edit], &Default::default()).unwrap();
    assert_eq!(
        result.source,
        source.replace(
            "  note 1:1 C4+E4 1 80 id harmony",
            "  note 1:1 60 1 80 id harmony\r\n  note 1:1 64 1 87 id harmony_c1"
        )
    );
    let updated = compare(&mut cache, &result.source, "draft").unwrap();
    let notes = &updated.tracks[0].clips[0].notes;
    assert_eq!((notes[1].velocity, notes[4].velocity), (87, 87));
    assert!(Arc::ptr_eq(&pulse, &block(&cache, "pulse")));
    compare(&mut cache, &source, "draft").unwrap();
}

#[test]
fn same_revision_drafts_keep_their_own_patterns_state_and_late_meter_map() {
    use crate::{model::Document, plugin_state::resources::Resource};
    let draft = |name: &str, pitch: &str, meter: &str| {
        let resource = Resource::of(name.as_bytes()).unwrap();
        Document {
            revision: 7,
            file: name.into(),
            source: SOURCE
                .replace("velto 1", "velto 1 id shared")
                .replace("C4+E4", pitch)
                .replace(
                    "finish",
                    &format!(
                        "plugin_state fx missing 1 {resource}\nmeter_point change 3 {meter}\nfinish"
                    ),
                ),
            project: None,
            error: None,
        }
    };
    let first = draft("First", "C4+E4", "3/4");
    let second = draft("Second", "D4+F4", "5/4");
    assert_eq!(first.revision, second.revision);
    let mut cache = ParseCache::default();
    for (doc, midi, start) in [(&first, 72, 11.), (&second, 74, 13.), (&first, 72, 11.)] {
        let (project, states) = cache.parse_document(&doc.source, "opening").unwrap();
        let full = parse_document(&doc.source, "opening").unwrap();
        assert_eq!(json!((&project, &states)), json!(full));
        assert_eq!(project.id, "shared");
        assert_eq!(project.tracks[0].clips[0].notes[0].midi, midi);
        assert_eq!(project.tracks[0].clips[1].start, start);
        assert_eq!(states.len(), 1);
        assert_eq!(
            states["fx"].component,
            Resource::of(doc.file.as_bytes()).unwrap()
        );
    }
}

#[test]
fn failed_expansion_after_shortening_then_repair_matches_the_full_parser() {
    let mut cache = ParseCache::default();
    let initial = SOURCE.replace("id tail", "id harmony_r2");
    compare(&mut cache, &initial, "draft").unwrap();
    let short = initial.replace("repeat 2", "repeat 1");
    assert_eq!(
        compare(&mut cache, &short, "draft").unwrap().tracks[0].clips[0]
            .notes
            .len(),
        3
    );
    let retained = block(&cache, "motif");
    let bad = short
        .replace("repeat 1", "repeat 3")
        .replace("x..x", ".x.x");
    let error = compare(&mut cache, &bad, "draft").unwrap_err();
    assert_eq!(
        error,
        "Line 7: Expanded note IDs must be unique and at most 128 bytes."
    );
    let diagnostic = crate::format::diagnostic(&bad).unwrap();
    assert_eq!(diagnostic.line, 7);
    assert_eq!(format!("Line 7: {}", diagnostic.message), error);
    assert!(Arc::ptr_eq(&retained, &block(&cache, "motif")));
    let repaired = bad.replace("id harmony_r2", "id tail");
    let project = compare(&mut cache, &repaired, "draft").unwrap();
    let notes = &project.tracks[0].clips[0].notes;
    assert_eq!(notes.len(), 9);
    assert_eq!(notes[8].id, "keys:a:tail_r2");
    assert_eq!(project.tracks[0].clips[1].notes[0].start, 1.);
    compare(&mut cache, &initial, "draft").unwrap();
}

#[test]
fn actual_pattern_budget_reports_the_first_overflow_then_accepts_a_repair() {
    let rows = format!("step C4 \"{}\"\n", "x".repeat(10_000)).repeat(9);
    let boundary = format!(
        "velto 1\ntitle \"Budget\"\ntempo 120\nmeter 4/4\nbars 4\ntrack t \"T\"\nend\npattern prefix 1\n{rows}step C4 \"{}\"\nend\npattern tail 1\nnote 1:1 C4 1\nnote 1:2 E4 1\nend\nfinish",
        "x".repeat(9_998)
    );
    let mut cache = ParseCache::default();
    compare(&mut cache, &boundary, "draft").unwrap();
    assert_eq!(block(&cache, "prefix").pattern.notes.len(), 99_998);
    assert_eq!(block(&cache, "tail").pattern.notes.len(), 2);
    let extra = boundary.replacen("step C4 \"", "step C4 \"x", 1);
    let error = compare(&mut cache, &extra, "draft").unwrap_err();
    assert_eq!(
        error,
        "Line 22: Patterns contain more than 100,000 notes in total."
    );
    let repaired = extra.replace("note 1:2 E4 1\n", "");
    compare(&mut cache, &repaired, "draft").unwrap();
    assert_eq!(block(&cache, "prefix").pattern.notes.len(), 99_999);
    assert_eq!(block(&cache, "tail").pattern.notes.len(), 1);
}
