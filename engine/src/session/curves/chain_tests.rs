use super::*;

#[test]
fn linked_axes_use_normalized_inputs_and_detach_preserves_the_result() {
    let (dir, mut s) = session();
    edit(&mut s, shared()).unwrap();
    edit(
        &mut s,
        json!([
            {"action":"detach","id":"wet","source":"follower"},
            {"action":"replace_range","source":"follower","start":0,"end":2,"points":[
                {"id":"a","beat":0,"value":0.2},{"id":"b","beat":1,"value":1}
            ]},
            {"action":"set_link","id":"wet","link":{"driver":"modulation","axis":"time"}}
        ]),
    )
    .unwrap();
    assert_eq!(sample(&mut s, REVERB, 5.)["value"], 18.);
    edit(
        &mut s,
        json!([{"action":"replace_range","source":"rise","start":0,"end":2,"points":[
            {"id":"a","beat":0,"value":0.75},{"id":"b","beat":1.5,"value":0.25}
        ]}]),
    )
    .unwrap();
    assert_eq!(sample(&mut s, REVERB, 6.5)["value"], 10.);
    let saved = s.doc.source.clone();
    assert!(
        edit(
            &mut s,
            json!([{"action":"delete_instance","id":"modulation"}])
        )
        .is_err()
    );
    assert!(
        edit(
            &mut s,
            json!([{"action":"set_link","id":"modulation","link":{"driver":"wet","axis":"time"}}])
        )
        .is_err()
    );
    assert_eq!(s.doc.source, saved);
    edit(
        &mut s,
        json!([{"action":"set_link","id":"wet","link":{"driver":"modulation","axis":"value"}}]),
    )
    .unwrap();
    let path = s.path.clone();
    drop(s);
    let mut s = Session::open(path, dir.path().join("settings.json"));
    assert_eq!(sample(&mut s, REVERB, 5.)["value"], 25.);
    edit(
        &mut s,
        json!([
            {"action":"detach","id":"wet","source":"free"},
            {"action":"delete_instance","id":"modulation"}
        ]),
    )
    .unwrap();
    assert_eq!(sample(&mut s, REVERB, 5.)["value"], 25.);
    assert_eq!(
        s.project()
            .unwrap()
            .curves
            .source("follower")
            .unwrap()
            .points[1]
            .value,
        1.
    );
}

#[test]
fn expression_follows_one_occurrence_without_affecting_its_chord() {
    let (dir, mut s) = session();
    edit(&mut s, shared()).unwrap();
    let clip = s.project().unwrap().tracks[0].clips[0].clone();
    let first = &clip.notes[0].id;
    let other = &clip.notes[1].id;
    let address = "midi:keys:1:channel_pressure";
    edit(
        &mut s,
        json!([
            place("pressure",address,0,100),
            {"action":"bind_note","id":"pressure","note_id":first},
            place("accent","track:keys:velocity",120,50),
            {"action":"bind_note","id":"accent","note_id":first}
        ]),
    )
    .unwrap();
    let read = |s: &mut Session, note: &str, beat: f64| {
        run(
            s,
            json!({"op":"sample_curve","address":address,"note_id":note,"beat":beat}),
        )
        .unwrap()
    };
    let velocity = |s: &mut Session, note: &str| {
        run(
            s,
            json!({"op":"sample_curve","address":"track:keys:velocity","note_id":note}),
        )
        .unwrap()
    };
    assert_eq!(read(&mut s, first, 5.5)["value"], 50.);
    assert!(read(&mut s, other, 5.5)["value"].is_null());
    assert!(sample(&mut s, address, 5.5)["value"].is_null());
    assert_eq!(velocity(&mut s, first)["value"], 120);
    assert_eq!(velocity(&mut s, other)["value"], clip.notes[1].velocity);
    let revision = s.doc.revision;
    run(&mut s,json!({"op":"edit_note","revision":revision,"track":"keys","clip":clip.uid,"action":"update","note_id":first,"start":2,"length":0.5})).unwrap();
    let path = s.path.clone();
    drop(s);
    let mut s = Session::open(path, dir.path().join("settings.json"));
    assert!(read(&mut s, first, 5.5)["value"].is_null());
    assert_eq!(read(&mut s, first, 6.25)["value"], 50.);
    assert_eq!(velocity(&mut s, first)["beat"], 6.);
    assert!(
        edit(
            &mut s,
            json!([{"action":"bind_note","id":"pressure","note_id":"unknown"}])
        )
        .is_err()
    );
    edit(
        &mut s,
        json!([{"action":"bind_note","id":"pressure","note_id":null}]),
    )
    .unwrap();
    assert_eq!(sample(&mut s, address, 6.25)["value"], 50.);
}

#[test]
fn brush_arithmetic_uses_original_knots_and_is_atomic() {
    let (_dir, mut s) = session();
    edit(&mut s, shared()).unwrap();
    let before = s.doc.source.clone();
    for (mode, expected) in [
        ("replace", 0.25),
        ("add", 0.75),
        ("subtract", 0.25),
        ("multiply", 0.125),
        ("minimum", 0.25),
        ("maximum", 0.5),
        ("mix", 0.4375),
        ("smooth", 0.5),
    ] {
        let rev = s.doc.revision;
        let changes = json!([
            {"action":"detach","id":"wet","source":format!("local_{mode}")},
            {"action":"brush","id":"wet","mode":mode,"amount":0.25,"points":[
              {"id":"a","beat":0,"value":0.25},{"id":"middle","beat":1,"value":0.25},{"id":"b","beat":2,"value":0.25}
            ]}
        ]);
        edit(&mut s, changes).unwrap();
        assert_eq!(
            sample(&mut s, REVERB, 5.)["value"],
            30. - 20. * expected,
            "{mode}"
        );
        assert_eq!(sample(&mut s, CC1, 5.)["value"], 65.);
        run(&mut s, json!({"op":"undo","revision":rev+1})).unwrap();
        assert_eq!(s.doc.source, before);
    }
    let bad = json!([{"action":"brush","id":"wet","mode":"mix","amount":1.1,"points":[{"id":"new","beat":0,"value":1}]}]);
    assert!(edit(&mut s, bad).is_err());
    assert_eq!(s.doc.source, before);
}

fn stages() -> Value {
    json!([
        {"id":"repeat","enabled":true,"effect":{"op":"loop","cycles":2}},
        {"id":"flip","enabled":true,"effect":{"op":"invert"}},
        {"id":"lift","enabled":false,"effect":{"op":"offset","amount":0.25}},
        {"id":"scale","enabled":true,"effect":{"op":"strength","factor":0.5}}
    ])
}

#[test]
fn chain_order_bypass_preset_copy_detach_and_bake_round_trip() {
    let (dir, mut s) = session();
    edit(&mut s, shared()).unwrap();
    edit(
        &mut s,
        json!([
            {"action":"set_chain","id":"wet","chain":stages()},
            {"action":"save_preset","id":"wet","preset":"fall"},
            {"action":"linked_copy","id":"wet","instance":"second","transform":"map2","start":8},
            {"action":"detach","id":"second","source":"private"}
        ]),
    )
    .unwrap();
    assert_eq!(sample(&mut s, REVERB, 2.)["value"], 20.);
    assert_eq!(sample(&mut s, REVERB, 3.5)["value"], 25.);
    assert_eq!(sample(&mut s, REVERB, 5.)["value"], 20.);
    assert_eq!(sample(&mut s, REVERB, 8.)["source"], "private");
    assert_eq!(sample(&mut s, REVERB, 14.)["value"], 30.);
    assert_eq!(sample(&mut s, CC1, 5.)["value"], 65.);
    let mut reordered = stages();
    reordered.as_array_mut().unwrap().swap(1, 3);
    reordered[2]["enabled"] = json!(true);
    edit(
        &mut s,
        json!([{"action":"set_chain","id":"wet","chain":reordered}]),
    )
    .unwrap();
    assert_eq!(sample(&mut s, REVERB, 2.)["value"], 15.);
    assert_eq!(sample(&mut s, REVERB, 8.)["value"], 20.);
    let path = s.path.clone();
    drop(s);
    let mut s = Session::open(path.clone(), dir.path().join("settings.json"));
    let page = run(&mut s, json!({"op":"query","entity":"curve_presets"})).unwrap();
    assert_eq!(page["items"][0]["chain"], stages());
    let before = s.doc.source.clone();
    let revision = s.doc.revision;
    edit(
        &mut s,
        json!([
            {"action":"apply_preset","id":"wet","preset":"fall"},
            {"action":"bake","id":"wet","source":"printed"},
            {"action":"delete_preset","preset":"fall"}
        ]),
    )
    .unwrap();
    assert_eq!(s.doc.revision, revision + 1);
    assert_eq!(sample(&mut s, REVERB, 3.5)["value"], 25.);
    assert_eq!(sample(&mut s, REVERB, 5.)["source"], "printed");
    let baked = s.doc.source.clone();
    assert!(!baked.replace("\r\n", "").contains('\n'));
    run(&mut s, json!({"op":"undo","revision":revision+1})).unwrap();
    assert_eq!(s.doc.source, before);
    // Undo restores the chain. The previous bake still belongs to the pool.
    let duplicate = json!([{"action":"bake","id":"wet","source":"printed"}]);
    let err = edit(&mut s, duplicate).unwrap_err();
    assert!(err.1.contains("reuse_resource"));
    assert_eq!(s.read().unwrap(), before);
    run(&mut s, json!({"op":"redo","revision":revision+2})).unwrap();
    assert_eq!(s.doc.source, baked);
    drop(s);
    let mut s = Session::open(path, dir.path().join("settings.json"));
    let page = run(
        &mut s,
        json!({"op":"query","entity":"curve_instances","filter":{"id":"wet"}}),
    )
    .unwrap();
    assert_eq!(page["items"][0]["transform"]["id"], "map_wet");
    assert!(page["items"][0].get("chain").is_none());
    assert_eq!(sample(&mut s, REVERB, 3.5)["value"], 25.);
    assert_eq!(sample(&mut s, CC11, 5.)["value"], 85.);
}

#[test]
fn reject_invalid_or_excessive_stages_without_partial_writes() {
    let (_dir, mut s) = session();
    edit(&mut s, shared()).unwrap();
    let before = s.doc.source.clone();
    let rev = s.doc.revision;
    let stage = |id: &str, effect: Value| json!({"id":id,"enabled":true,"effect":effect});
    let cycles = json!({"op":"loop","cycles":256});
    for chain in [
        json!([stage("a", cycles.clone()), stage("b", cycles.clone())]),
        json!([stage("a", cycles.clone()), stage("a", cycles)]),
        json!([stage("a", json!({"op":"quantize_value","step":0}))]),
        json!([stage("a", json!({"op":"quantize_time","beats":1e-20}))]),
        json!([{"id":"off","enabled":false,"effect":{"op":"smooth","amount":1.1}}]),
        json!([
            stage("a", json!({"op":"loop","cycles":3})),
            stage("b", json!({"op":"quantize_time","beats":6}))
        ]),
        json!(
            (0..17)
                .map(|n| stage(&format!("a{n}"), json!({"op":"invert"})))
                .collect::<Vec<_>>()
        ),
    ] {
        assert!(
            edit(
                &mut s,
                json!([
                    {"action":"detach","id":"wet","source":"should_not_exist"},
                    {"action":"set_chain","id":"wet","chain":chain},
                    {"action":"bake","id":"wet","source":"never"}
                ])
            )
            .is_err(),
            "{chain}"
        );
        assert_eq!(s.doc.revision, rev);
        assert_eq!(s.doc.source, before);
    }
}
