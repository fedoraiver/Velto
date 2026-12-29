//! Only disposable projects, inert file metadata and project operations.
use super::*;

const MEDIA: &str = "media:take";
const SHAPE: &str = "curve_source:take";

fn add_media() -> Value {
    json!({"op":"edit_media","action":"add","id":"take","path":"takes//one.wav","duration_seconds":2.5})
}

fn add_shape() -> Value {
    json!({"action":"add_source","source":{"id":"take","length":2,"points":[
        {"id":"lo","beat":0,"value":0,"curve":"bezier","handles":[[0.25,0.2],[1,0.75]]},
        {"id":"hi","beat":2,"value":1,"incoming":0.8,"step_value":0.5}
    ]}})
}

fn instance(id: &str, track: &str) -> Value {
    json!({"id":id,"source":"take","start":2,"length":4,"target":format!("track:{track}:pan"),
        "transform":{"id":format!("map_{id}"),"from":-1,"to":1}})
}

fn import() -> Value {
    json!({"op":"transaction","edits":[add_media(),
        {"op":"edit_clip","action":"add","track":"a","media_id":"take","start":12},
        {"op":"edit_curves","changes":[add_shape(),
            {"action":"add_instance","instance":instance("first","a")},
            {"action":"add_instance","instance":instance("second","b")}]}
    ]})
}

fn original(dir: &TempDir) -> std::path::PathBuf {
    fs::create_dir(dir.path().join("takes")).unwrap();
    let path = dir.path().join("takes/one.wav");
    fs::write(&path, b"opaque external original").unwrap();
    path
}

fn points_to(s: &Session, path: &Path) {
    let source = &s.project().unwrap().media[0];
    assert_eq!(source.id, "take");
    assert_eq!(source.duration_seconds, Some(2.5));
    let resolved = crate::media::resolve(&s.path, &source.path).unwrap();
    assert_eq!(
        resolved.canonicalize().unwrap(),
        path.canonicalize().unwrap()
    );
    assert_eq!(fs::read(path).unwrap(), b"opaque external original");
}

#[test]
fn mixed_sources_count_placements_and_keep_versions_independent_of_instances() {
    let (dir, mut s) = fixture();
    let file = original(&dir);
    edit(&mut s, import());
    let media = item(&s, MEDIA);
    let shape = item(&s, SHAPE);
    assert_eq!(item(&s, RIFF)["users"], 2);
    assert_eq!(media["kind"], "media");
    assert_eq!(media["users"], 1);
    assert_eq!(media["size_bytes"], 0);
    assert!(!media.to_string().contains("one.wav"));
    assert_eq!(
        media["references"][0]["instance"],
        s.project().unwrap().tracks[0].clips[1].uid
    );
    assert_eq!(shape["kind"], "curve_source");
    assert_eq!(shape["users"], 2);
    assert!(shape["size_bytes"].as_u64().unwrap() > 0);
    assert_eq!(shape["references"][1]["transform"], "map_second");
    assert_eq!(shape["references"][1]["target"], "track:b:pan");
    let line = shape["references"][1]["line"].as_u64().unwrap() as usize;
    assert!(
        s.doc
            .source
            .lines()
            .nth(line - 1)
            .unwrap()
            .starts_with("curve_instance second ")
    );
    edit(
        &mut s,
        json!({"op":"reuse_resource","id":MEDIA,"track":"b","start":24}),
    );
    edit(
        &mut s,
        json!({"op":"edit_curves","changes":[
            {"action":"update_instance","id":"second","start":6,"to":0.5}
        ]}),
    );
    assert_eq!(item(&s, MEDIA)["users"], 2);
    assert_eq!(item(&s, MEDIA)["versions"], media["versions"]);
    assert_eq!(item(&s, SHAPE)["versions"], shape["versions"]);
    edit(
        &mut s,
        json!({"op":"edit_media","action":"relink","id":"take","path":"offline.mock"}),
    );
    assert_ne!(item(&s, MEDIA)["version"], media["version"]);
    assert!(
        run(
            &mut s,
            json!({"op":"reuse_resource","id":MEDIA,"version":media["version"]})
        )
        .is_err()
    );
    edit(&mut s, json!({"op":"undo"}));
    points_to(&s, &file);
    edit(&mut s, json!({"op":"redo"}));
    let mut edits = vec![];
    for r in item(&s, MEDIA)["references"].as_array().unwrap() {
        edits.push(
            json!({"op":"edit_clip","action":"delete","track":r["track"],"clip":r["instance"]}),
        );
    }
    edits.push(json!({"op":"edit_media","action":"delete","id":"take"}));
    edit(&mut s, json!({"op":"transaction","edits":edits}));
    assert_eq!(item(&s, MEDIA)["in_source"], false);
    assert_eq!(item(&s, MEDIA)["versions"].as_array().unwrap().len(), 2);
    edit(
        &mut s,
        json!({"op":"reuse_resource","id":MEDIA,"version":media["version"],"track":"a"}),
    );
    points_to(&s, &file);
    assert_eq!(item(&s, MEDIA)["users"], 1);
    assert_eq!(item(&s, MEDIA)["version"], media["version"]);
}

#[test]
fn shared_curve_versions_survive_detach_zero_users_delete_history_eviction_and_reopen() {
    let (_dir, mut s) = fixture();
    edit(&mut s, import());
    let shape = item(&s, SHAPE);
    let original = s.project().unwrap().curves.sources[0].clone();
    edit(
        &mut s,
        json!({"op":"edit_curves","changes":[
        {"action":"replace_range","source":"take","start":0,"end":2,"points":[
            {"id":"flat","beat":0,"value":0.25},{"id":"end","beat":2,"value":0.25}
        ]}]}),
    );
    let changed = item(&s, SHAPE);
    assert_ne!(changed["version"], shape["version"]);
    assert_eq!(changed["users"], 2);
    edit(
        &mut s,
        json!({"op":"edit_curves","changes":[
            {"action":"detach","id":"second","source":"detached"},
            {"action":"delete_instance","id":"first"}
        ]}),
    );
    assert_eq!(item(&s, SHAPE)["unused"], true);
    assert_eq!(item(&s, SHAPE)["in_source"], true);
    assert_eq!(item(&s, "curve_source:detached")["users"], 1);
    edit(
        &mut s,
        json!({"op":"edit_curves","changes":[{"action":"delete_source","id":"take"}]}),
    );
    assert_eq!(item(&s, SHAPE)["in_source"], false);
    let bad =
        json!({"op":"edit_curves","changes":[{"action":"detach","id":"second","source":"take"}]});
    assert_eq!(run(&mut s, bad).unwrap_err().0, "invalid");
    edit(&mut s, json!({"op":"undo"}));
    assert_eq!(item(&s, SHAPE)["version"], changed["version"]);
    edit(&mut s, json!({"op":"redo"}));
    for tempo in 121..=141 {
        edit(&mut s, json!({"op":"set_tempo","tempo":tempo}));
    }
    let path = s.path.clone();
    drop(s);
    let mut s = open(&path);
    let text = s.doc.source.clone();
    assert_eq!(item(&s, SHAPE)["version"], changed["version"]);
    assert!(
        run(
            &mut s,
            json!({"op":"reuse_resource","id":SHAPE,"instance":instance("second","a")})
        )
        .is_err()
    );
    assert_eq!(s.doc.source, text);
    edit(
        &mut s,
        json!({"op":"reuse_resource","id":SHAPE,"version":shape["version"],"instance":instance("third","a")}),
    );
    assert_eq!(s.project().unwrap().curves.source("take"), Some(&original));
    assert_eq!(item(&s, SHAPE)["version"], shape["version"]);
    assert_eq!(item(&s, SHAPE)["users"], 1);
    assert_eq!(s.undo.len(), 1);
    let events = s
        .execute(
            serde_json::from_value(json!({
                "op":"get_changes","since":0,"topics":["project"]
            }))
            .unwrap(),
        )
        .unwrap();
    assert_eq!(events["events"].as_array().unwrap().len(), 1);
    assert_eq!(events["events"][0]["operation"], "reuse_resource");
    assert_eq!(events["events"][0]["data"]["revision"], s.doc.revision);
    edit(&mut s, json!({"op":"undo"}));
    assert_eq!(s.doc.source, text);
    edit(&mut s, json!({"op":"redo"}));
    assert_eq!(s.project().unwrap().curves.source("take"), Some(&original));
}

#[test]
fn undone_import_reserves_both_ids_and_requires_a_package_for_retained_media() {
    let (dir, mut s) = fixture();
    let file = original(&dir);
    let before = s.doc.source.clone();
    edit(&mut s, import());
    let versions = [
        item(&s, MEDIA)["version"].clone(),
        item(&s, SHAPE)["version"].clone(),
    ];
    edit(&mut s, json!({"op":"undo"}));
    edit(&mut s, json!({"op":"redo"}));
    edit(&mut s, json!({"op":"undo"}));
    for id in [MEDIA, SHAPE] {
        edit(
            &mut s,
            json!({"op":"protect_resource","id":id,"protected":true}),
        );
        assert_eq!(item(&s, id)["users"], 0);
    }
    let rev = s.doc.revision;
    for add in [
        add_media(),
        json!({"op":"edit_curves","changes":[add_shape()]}),
    ] {
        for request in [
            add.clone(),
            json!({"op":"transaction","edits":[add]}),
            json!({"op":"preview_transaction","edits":[add]}),
        ] {
            assert_eq!(run(&mut s, request).unwrap_err().0, "invalid");
        }
    }
    assert_eq!(s.doc.revision, rev);
    assert_eq!(s.doc.source, before);
    assert_eq!(s.redo.len(), 1);
    edit(&mut s, json!({"op":"persist_project_id"}));
    assert!(s.redo.is_empty());
    fs::create_dir(dir.path().join("copies")).unwrap();
    s.allow_media_dirs(vec![dir.path().join("takes")]).unwrap();
    let packed = pack(&mut s, "copies/saved.veltopack");
    // A legacy template can retain media even when the source has no declarations.
    let templates = dir.path().join("templates");
    fs::create_dir(&templates).unwrap();
    let legacy = templates.join("project-Sources.velto-template");
    copy_resources(&s.doc.source, &s.path, &legacy, &s.doc.source).unwrap();
    fs::write(&legacy, &s.doc.source).unwrap();
    let original_path = s.path.clone();
    let (_, message) = run(
        &mut s,
        json!({"op":"new_from_template","id":"Sources","path":"copies/created.veltopack"}),
    )
    .unwrap_err();
    assert!(message.contains("pack_project"));
    assert!(!dir.path().join("copies/created.veltopack").exists());
    assert_eq!(s.path, original_path);
    drop(s);
    for mut copy in [open(&original_path), open_package(&packed)] {
        for (id, version) in [MEDIA, SHAPE].into_iter().zip(&versions) {
            let row = item(&copy, id);
            assert_eq!(row["in_source"], false);
            assert_eq!(row["protected"], true);
            if id == MEDIA && copy.workspace.is_some() {
                // The relative member path is part of the media version.
                assert_ne!(&row["version"], version);
            } else {
                assert_eq!(&row["version"], version);
            }
            edit(&mut copy, json!({"op":"reuse_resource","id":id}));
            assert_eq!(item(&copy, id)["in_source"], true);
            assert_eq!(item(&copy, id)["version"], row["version"]);
        }
        if copy.workspace.is_some() {
            let member = &copy.project().unwrap().media[0].path;
            assert!(member.starts_with("Media/"));
            points_to(&copy, &copy.path.with_file_name(member));
        } else {
            points_to(&copy, &file);
        }
    }
    assert_eq!(fs::read(file).unwrap(), b"opaque external original");
}

#[test]
fn template_package_keeps_an_undone_protected_curve_reusable() {
    let (_dir, mut s) = fixture();
    edit(&mut s, json!({"op":"edit_curves","changes":[add_shape()]}));
    let shape = s.project().unwrap().curves.sources[0].clone();
    edit(&mut s, json!({"op":"undo"}));
    edit(
        &mut s,
        json!({"op":"protect_resource","id":SHAPE,"protected":true}),
    );
    edit(&mut s, json!({"op":"save_template","id":"Curve"}));
    let result = run(
        &mut s,
        json!({"op":"new_from_template","id":"Curve","path":"curve.veltopack"}),
    )
    .unwrap();
    let mut copy = open_package(Path::new(result["project"].as_str().unwrap()));
    assert_eq!(item(&copy, SHAPE), item(&s, SHAPE));
    edit(&mut copy, json!({"op":"reuse_resource","id":SHAPE}));
    assert_eq!(copy.project().unwrap().curves.source("take"), Some(&shape));
    assert_eq!(item(&s, SHAPE)["in_source"], false);
}
