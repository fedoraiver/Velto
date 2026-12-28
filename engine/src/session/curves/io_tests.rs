//! Curve files, immutable previews, project edits and worker permissions only.
use super::*;
use crate::model::curves::CurveSource;

fn preview(s: &mut Session, input: Value, options: Value) -> Outcome<Value> {
    run(
        s,
        json!({"op":"preview_curve_import","input":input,"options":options}),
    )
}

fn shape(value: &Value) -> CurveSource {
    serde_json::from_value(value["paths"][0]["source"].clone()).unwrap()
}

#[test]
fn paths_share_targets_without_writing_until_one_undoable_commit() {
    let (_dir, mut s) = session();
    let before = s.doc.source.clone();
    let revision = s.doc.revision;
    let mut request = json!({"op":"preview_curve_import","input":{"format":"svg",
        "text":r#"<svg viewBox="0 0 100 100"><g><path d="M0 100 L100 0"/><path d="M0 0 Q50 100 100 0"/></g></svg>"#},
        "options":{"start":2,"length":6},
        "targets":[{"target":CC1,"from":20,"to":110},{"path":0,"target":CC11,"from":45,"to":125},
            {"path":1,"target":REVERB,"from":30,"to":10}]});
    let proposal = run(&mut s, request.clone()).unwrap();
    serde_json::from_value::<crate::model::curve_io::ImportPreview>(proposal.clone()).unwrap();
    assert_eq!(proposal["paths"].as_array().unwrap().len(), 2);
    assert_eq!(proposal["changes"].as_array().unwrap().len(), 5);
    assert_eq!(
        proposal["changes"][2]["instance"]["source"],
        proposal["changes"][3]["instance"]["source"]
    );
    assert_ne!(
        proposal["changes"][2]["instance"]["source"],
        proposal["changes"][4]["instance"]["source"]
    );
    assert_eq!(proposal["revision"], revision);
    assert_eq!(run(&mut s, request.clone()).unwrap(), proposal);
    request["targets"][0]["path"] = json!(2);
    assert!(run(&mut s, request.clone()).is_err());
    request["targets"][0] = json!({"target":CC1,"to":128});
    assert!(run(&mut s, request).is_err());
    assert_eq!(s.doc.revision, revision);
    assert!(s.undo.is_empty());
    assert_eq!(fs::read_to_string(&s.path).unwrap(), before);
    let commit = json!({"op":"edit_curves","revision":revision,"changes":proposal["changes"]});
    run(&mut s, commit.clone()).unwrap();
    assert_eq!(sample(&mut s, CC1, 5.)["value"], 65.);
    assert_eq!(sample(&mut s, CC11, 5.)["value"], 85.);
    assert_eq!(sample(&mut s, REVERB, 5.)["value"], 20.);
    assert_eq!(run(&mut s, commit).unwrap_err().0, "conflict");
    assert_eq!(s.undo.len(), 1);
    let revision = s.doc.revision;
    run(&mut s, json!({"op":"undo","revision":revision})).unwrap();
    assert_eq!(fs::read_to_string(&s.path).unwrap(), before);
    assert_eq!(s.doc.source, before);
    assert!(s.project().unwrap().curves.sources.is_empty());
}

#[test]
fn svg_folds_use_actual_crossings_vertical_edges_and_path_distance() {
    let (_dir, mut s) = session();
    let path = json!({"format":"svg","text":"m0 0 l2 2 v-2 l-2 2"});
    for (fold, first) in [("upper", 1.), ("lower", 0.)] {
        let result = preview(&mut s, path.clone(), json!({"fold":fold})).unwrap();
        let curve = shape(&result);
        assert_eq!(curve.points.len(), 3);
        assert_eq!(curve.at(0., false), Some(first));
        assert_eq!(curve.at(0.5, false), Some(0.5));
        assert_eq!(curve.at(1., false), Some(first));
    }
    let split = preview(&mut s, path.clone(), json!({})).unwrap();
    assert_eq!(split["paths"].as_array().unwrap().len(), 2);
    let unfolded = shape(&preview(&mut s, path, json!({"fold":"progress"})).unwrap());
    assert_eq!(unfolded.points.len(), 4);
    assert!(unfolded.points[1].beat > 1. / 3.);
    let vertical = json!({"format":"svg","text":"M0 0V1"});
    assert!(preview(&mut s, vertical.clone(), json!({})).is_err());
    let unfolded = preview(&mut s, vertical, json!({"fold":"progress"})).unwrap();
    assert_eq!(shape(&unfolded).at(1., false), Some(0.));
    let curved = preview(
        &mut s,
        json!({"format":"svg","text":"M0 0 C0 1 1 1 1 0 S2 -1 2 0 M0 1 A1 1 0 0 1 2 1 Z"}),
        json!({"fold":"progress"}),
    )
    .unwrap();
    assert_eq!(curved["paths"].as_array().unwrap().len(), 2);
    assert!(shape(&curved).points.len() > 24);
}

#[test]
fn transform_reports_collisions_samples_and_native_error_without_writes() {
    let (_dir, mut s) = session();
    let points =
        json!([{"id":"p","x":0.1,"y":10},{"id":"q","x":0.2,"y":50},{"id":"r","x":1,"y":100}]);
    let revision = s.doc.revision;
    let x = json!({"grid":{"kind":"regular","interval":{"kind":"beats","step":1}}});
    let y = json!({"grid":{"kind":"levels","min":0,"max":100,"count":5}});
    let result = run(
        &mut s,
        json!({"op":"preview_curve_transform","transform":{
        "kind":"quantize","points":points,"x":x,"y":y,"merge":"average"}}),
    )
    .unwrap();
    assert_eq!(result["conflicts"][0]["kept_id"], "q");
    let parsed =
        serde_json::from_value::<crate::model::curve_io::TransformPreview>(result.clone()).unwrap();
    assert_eq!(parsed.max_shift, 0.2);
    assert_eq!(result["conflicts"][0]["candidates"][0]["y"], 10.);
    assert_eq!(result["points"][0], json!({"id":"q","x":0.,"y":25.}));
    assert!(result["max_error"].as_f64().unwrap() > 20.);
    let r=run(&mut s,json!({"op":"preview_curve_transform","transform":{
        "kind":"resample","points":result["points"],"interval":{"kind":"milliseconds","step":250}}})).unwrap();
    assert_eq!(r["points"][1]["x"], 0.5);
    assert_eq!(r["points"][1]["y"], 62.5);
    assert_eq!(r["generated_ids"][0], r["points"][1]["id"]);
    let step = run(
        &mut s,
        json!({"op":"preview_curve_transform","transform":{
        "kind":"staircase","points":r["points"]}}),
    )
    .unwrap();
    assert_eq!(step["interpolation"], "hold");
    assert_eq!(step["points"], r["points"]);
    assert!(
        run(
            &mut s,
            json!({"op":"preview_curve_transform","transform":{
        "kind":"resample","points":points,"interval":{"kind":"beats","step":1e-9}}})
        )
        .is_err()
    );
    assert_eq!(revision, s.doc.revision);
    assert!(s.undo.is_empty());
}

#[test]
fn import_controls_use_source_crop_project_time_and_normalized_axes() {
    let (_dir, mut s) = session();
    let txt = json!({"format":"txt","text":"# envelope\n0\n1\n0"});
    let r = preview(
        &mut s,
        txt.clone(),
        json!({"unit":"milliseconds","sample_step":250,"start":4}),
    )
    .unwrap();
    assert_eq!(shape(&r).length, 2.);
    let p = json!({"format":"points","points":[[1,0],[2,2],[3,4]]});
    let r = preview(
        &mut s,
        p.clone(),
        json!({"start":3,"length":4,"crop":[1.5,3],"repeat":2,
        "flip_x":true,"flip_y":true,"range":[0.2,0.8]}),
    )
    .unwrap();
    let curve = shape(&r);
    assert_eq!(curve.length, 4.);
    assert_eq!(curve.at(0., false), Some(0.2));
    assert!((curve.at(1.5, false).unwrap() - 0.5375).abs() < 1e-10);
    assert_eq!(curve.at(2., false), Some(0.2));
    assert_eq!(r["paths"][0]["conflicts"].as_array().unwrap().len(), 1);
    let r = preview(&mut s, txt.clone(), json!({"smooth":0.99,"simplify":0.02})).unwrap();
    assert_eq!(shape(&r).points.len(), 2);
    assert_eq!(r["paths"][0]["max_error"], 1.);
    let p = json!({"format":"points","points":[[0,0],[0.39,0.6],[1,1]]});
    let x = json!({"grid":{"kind":"regular","interval":{"kind":"beats","step":0.5}}});
    let y = json!({"grid":{"kind":"levels","min":0,"max":1,"count":3}});
    let only_x = shape(&preview(&mut s, p.clone(), json!({"x":x})).unwrap());
    assert_eq!((only_x.points[1].beat, only_x.points[1].value), (0.5, 0.6));
    let only_y = shape(&preview(&mut s, p, json!({"y":y})).unwrap());
    assert_eq!((only_y.points[1].beat, only_y.points[1].value), (0.39, 0.5));
    edit(&mut s, shared()).unwrap();
    let mixed =
        shape(&preview(&mut s, txt, json!({"blend":{"source":"rise","amount":0.5}})).unwrap());
    assert_eq!(mixed.at(1., false), Some(0.75));
    assert_eq!(mixed.at(2., false), Some(0.5));
    assert_eq!(s.undo.len(), 1);
}

#[test]
fn clipboard_files_and_native_brush_round_trip_without_replacing_files() {
    let (dir, mut s) = session();
    let brush = json!({"id":"pen","length":2,"points":[
        {"id":"p","beat":0,"value":0,"curve":"bezier","handles":[[0.2,0.8],[0.9,0.2]],"step_value":0.2},
        {"id":"q","beat":1,"value":0.6,"curve":"hold","incoming":0.7},
        {"id":"r","beat":2,"value":1,"curve":"linear"}]});
    let before = s.doc.source.clone();
    for (format, suffix) in [
        ("csv", "csv"),
        ("txt", "txt"),
        ("svg", "svg"),
        ("json", "json"),
        ("preset", "velto-curve"),
    ] {
        let name = format!("shape.{suffix}");
        let exported = run(
            &mut s,
            json!({"op":"export_curve","source":brush,"format":format}),
        )
        .unwrap();
        let file = json!({"op":"export_curve","source":brush,"format":format,"path":name});
        let saved = run(&mut s, file.clone()).unwrap();
        assert!(saved.get("text").is_none());
        assert!(run(&mut s, file).is_err());
        assert_eq!(
            fs::read_to_string(dir.path().join(&name)).unwrap(),
            exported["text"]
        );
        let result = preview(
            &mut s,
            json!({"format":format,"text":exported["text"]}),
            json!({}),
        )
        .unwrap();
        let from_disk = preview(&mut s, json!({"format":format,"path":name}), json!({})).unwrap();
        assert_eq!(result, from_disk);
        let absolute = preview(
            &mut s,
            json!({"format":format,"path":saved["path"]}),
            json!({}),
        )
        .unwrap();
        assert_eq!(result, absolute);
        let curve = shape(&result);
        assert_eq!(curve.at(0., false), Some(0.));
        assert_eq!(curve.at(curve.length, false), Some(1.));
        if format == "preset" {
            let source: CurveSource = serde_json::from_value(brush.clone()).unwrap();
            assert_eq!(source.points, curve.points);
            assert_eq!(curve.length, 2.);
            assert_eq!(result["paths"][0]["sampled_preset"], false);
        }
    }
    let table = run(
        &mut s,
        json!({"op":"export_curve","source":brush,"format":"json","interval":0.5}),
    )
    .unwrap();
    let rows: Vec<[f64; 2]> = serde_json::from_str(table["text"].as_str().unwrap()).unwrap();
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[3], [1.5, 0.6]);
    for path in [
        "shapes.velto",
        "../escape.json",
        "shapes.velto:alt.json",
        "settings.json",
        "NUL.json",
        "shape.csv",
    ] {
        assert!(
            run(
                &mut s,
                json!({"op":"export_curve","source":brush,"format":"json","path":path})
            )
            .is_err(),
            "{path}"
        );
    }
    assert_eq!(fs::read_to_string(&s.path).unwrap(), before);
    assert!(s.undo.is_empty());
}

#[test]
fn preset_vertical_remap_includes_earlier_messages_at_the_same_beat() {
    let (_dir, mut s) = session();
    let preset = run(
        &mut s,
        json!({"op":"export_curve","format":"preset","source":{
            "id":"commands","length":2,"points":[{
                "id":"p","beat":0,"value":1,"curve":"hold",
                "midi":{"order":6,"before":[[1,0],[4,0.25]]}
            }]
        }}),
    )
    .unwrap();
    let result = preview(
        &mut s,
        json!({"format":"preset","text":preset["text"]}),
        json!({"flip_y":true,"range":[0.25,0.75]}),
    )
    .unwrap();
    let path = &result["paths"][0];
    assert_eq!(path["sampled_preset"], false);
    let point = &path["source"]["points"][0];
    assert_eq!(point["value"], 0.25);
    assert_eq!(
        point["midi"],
        json!({"order":6,"before":[[1,0.75],[4,0.625]]})
    );
    assert!(s.undo.is_empty());
}

#[test]
fn malformed_and_oversized_input_never_installs_shapes_or_loads_resources() {
    let (dir, mut s) = session();
    let before = s.doc.source.clone();
    for d in [
        r#"<!DOCTYPE svg [<!ENTITY x SYSTEM "file:///missing">]><svg><path d="&x;"/></svg>"#,
        r#"<svg><script/><path d="M0 0L1 1"/></svg>"#,
        r#"<svg><image href="https://invalid.example"/><path d="M0 0L1 1"/></svg>"#,
        r#"<svg><path onload="x()" d="M0 0L1 1"/></svg>"#,
        r#"<svg><path fill="url(#foreign)" d="M0 0L1 1"/></svg>"#,
        r#"<g transform="translate(1,2)"><path d="M0 0L1 1"/></g>"#,
        r#"<svg><rect width="50"/></svg>"#,
        "M0 0 A1e200 1 0 1 1 1 1",
        "M0 0 L1e999 2",
        "M0 0 Z Z",
        "L1 1",
        "M1",
    ] {
        assert!(
            preview(&mut s, json!({"format":"svg","text":d}), json!({})).is_err(),
            "{d}"
        );
    }
    let bomb = "M0 0 Q0 1 1 0".repeat(65);
    assert!(preview(&mut s, json!({"format":"svg","text":bomb}), json!({})).is_err());
    for (format, text) in [
        ("csv", "0,1\n1,NaN"),
        ("txt", "1\n2 3"),
        ("json", "[[0,1],{}]"),
        ("json", "[[0,1],[1,1]] trailing"),
        (
            "preset",
            r#"{"version":2,"source":{"id":"x","length":1,"points":[]}}"#,
        ),
    ] {
        assert!(preview(&mut s, json!({"format":format,"text":text}), json!({})).is_err());
    }
    fs::write(dir.path().join("big.txt"), vec![b'1'; 4 * 1024 * 1024 + 1]).unwrap();
    assert!(preview(&mut s, json!({"format":"txt","path":"big.txt"}), json!({})).is_err());
    let samples = json!({"format":"json","text":serde_json::to_string(&vec![0;20001]).unwrap()});
    assert!(preview(&mut s, samples, json!({})).is_err());
    let p = json!({"format":"points","points":[[0,1],[1,0]]});
    for options in [
        json!({"repeat":129}),
        json!({"crop":[0,2]}),
        json!({"sample_step":0}),
        json!({"smooth":2}),
        json!({"blend":{"source":"missing","amount":0.5}}),
        json!({"input_range":[1,1]}),
        json!({"length":0}),
    ] {
        assert!(preview(&mut s, p.clone(), options).is_err());
    }
    for input in [
        json!({"format":"midi","text":"invalid"}),
        json!({"format":"txt","path":"a.txt","text":"1\n2"}),
    ] {
        assert!(
            serde_json::from_value::<crate::api::Command>(
                json!({"op":"preview_curve_import","input":input})
            )
            .is_err()
        );
    }
    assert_eq!(before, s.doc.source);
    assert!(s.undo.is_empty());
}
