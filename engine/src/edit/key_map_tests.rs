use super::*;

#[test]
fn key_map_history_preserves_midi_text_and_selection() {
    let (mut s, _dir) = session();
    let original = s.doc.source.clone();
    let notes = json!(s.project().unwrap().tracks[0].clips[0].notes);
    let selection = (s.state.track.clone(), s.state.clip.clone());
    let map = json!({"keys":[
        {"midi":72,"name":"Bell // \"high\"","color":[0,255,128],"comment":"A \\ B","keyswitch":true},
        {"midi":0,"name":"Low"}
    ]});
    save(&mut s, json!({"op":"set_key_map","track":"keys","map":map}));
    let track = &s.project().unwrap().tracks[0];
    let key = track.mapped_key(72).unwrap().1;
    assert_eq!(key.name.as_deref(), Some("Bell // \"high\""));
    assert_eq!(key.comment.as_deref(), Some("A \\ B"));
    assert_eq!(key.color, Some([0, 255, 128]));
    assert!(key.keyswitch);
    assert!(s.project().unwrap().tracks[1].key_maps.is_empty());
    assert_eq!(json!(track.clips[0].notes), notes);
    assert_eq!(
        (&s.state.track, &s.state.clip),
        (&selection.0, &selection.1)
    );
    let saved = s.doc.source.clone();
    let response = s
        .execute(Command::Query {
            entity: "tracks".into(),
            fields: Some(vec!["id".into(), "key_maps".into()]),
            filter: None,
            offset: None,
            limit: None,
        })
        .unwrap();
    assert_eq!(
        response["items"][0]["key_maps"]["track"]["keys"][0],
        map["keys"][0]
    );
    save(&mut s, json!({"op":"undo"}));
    assert_eq!(s.doc.source, original);
    save(&mut s, json!({"op":"redo"}));
    assert_eq!(s.doc.source, saved);
    save(
        &mut s,
        json!({"op":"set_key_map","track":"keys","map":{"keys":[]}}),
    );
    assert_eq!(s.doc.source, original);
}

#[test]
fn key_map_validation_and_atomic_batches() {
    let (mut s, _dir) = session();
    let before = s.doc.source.clone();
    let rev = s.doc.revision;
    let edit =
        json!({"op":"set_key_map","track":"keys","map":{"keys":[{"midi":4,"name":"Brush"}]}});
    let mut stale = edit.clone();
    stale["revision"] = json!(rev + 1);
    assert_eq!(send(&mut s, stale)["ok"], false);
    for invalid in [
        json!({"keys":[{"midi":128,"name":"High"}]}),
        json!({"keys":[{"midi":4,"name":"A"},{"midi":4,"name":"B"}]}),
        json!({"keys":[{"midi":4,"comment":"bad\nfinish"}]}),
    ] {
        let edits = vec![
            edit.clone(),
            json!({"op":"set_key_map","track":"keys","map":invalid}),
        ];
        assert!(s.transaction(rev, edits, false).is_err());
    }
    s.transaction(rev, vec![edit.clone()], true).unwrap();
    assert_eq!(s.doc.source, before);
    assert_eq!(s.doc.revision, rev);
    assert!(s.undo.is_empty());
    s.transaction(
        rev,
        vec![
            edit.clone(),
            json!({"op":"set_key_map","track":"master","map":edit["map"]}),
        ],
        false,
    )
    .unwrap();
    assert_eq!(s.undo.len(), 1);
    save(&mut s, json!({"op":"undo"}));
    assert_eq!(s.doc.source, before);
}

#[test]
fn key_map_independent_scopes_and_comments() {
    let source = SOURCE.replace("  sound sine// wave",
        "  insert first 0\n  insert second 0\n  key 24 name \"Track\" // keep\n  key 25   name \"Other\"")
        .replace("finish",concat!(
            "instrument_key a 24 name \"One\" keyswitch\n",
            "instrument_key b 24 name \"Two\" // two\n",
            "plugin_device b keys second vst3 00112233445566778899AABBCCDDEEFF - on\n",
            "plugin_device a keys first vst3 00112233445566778899AABBCCDDEEFF - on\nfinish"));
    let project = format::parse(&source).unwrap();
    let track = &project.tracks[0];
    assert_eq!(track.mapped_key(24).unwrap().0, None);
    assert_eq!(
        track.key_maps.instances["b"]
            .get(24)
            .unwrap()
            .name
            .as_deref(),
        Some("Two")
    );
    let mut map = track.key_maps.track.clone();
    map.keys.retain(|k| k.midi != 24);
    let reset = edit::key_map(&project, &source, "keys", None, &map)
        .unwrap()
        .source;
    assert!(reset.contains("// keep\n  key 25   name \"Other\""));
    let project = format::parse(&reset).unwrap();
    let (scope, key) = project.tracks[0].mapped_key(24).unwrap();
    assert_eq!(scope, Some("a"));
    assert!(key.keyswitch);
    assert!(edit::key_map(&project, &reset, "master", Some("a"), &map).is_err());
    let cleared = edit::key_map(&project, &reset, "keys", Some("a"), &Default::default())
        .unwrap()
        .source;
    assert!(cleared.contains("instrument_key b 24 name \"Two\" // two"));
    assert_eq!(
        format::parse(&cleared).unwrap().tracks[0]
            .mapped_key(24)
            .unwrap()
            .0,
        Some("b")
    );
    assert!(format::parse(&source.replace("instrument_key b", "instrument_key missing")).is_err());
    assert!(format::parse(&source.replace("key 25", "key 24")).is_err());
}
