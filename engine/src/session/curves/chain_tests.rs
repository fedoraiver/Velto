use super::*;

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
            {"action":"detach","id":"wet","source":"local"},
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
