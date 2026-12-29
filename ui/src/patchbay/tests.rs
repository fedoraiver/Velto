use super::*;
use serde_json::json;

fn document() -> Document {
    let track = |id: &str, name: &str, output: Option<&str>| {
        json!({"id":id,"name":name,"color":[91,150,240],"line":1,"sound":"sine",
            "gain_db":0,"pan":0,"mute":false,"solo":false,"clips":[],"output":output})
    };
    let mut room = track("room", "Room", None);
    room["sends"] = json!([{"id":"duck","tap":"post","target":"hats:slot","gain_db":0}]);
    let mut hats = track("hats", "Soft Hats", Some("bus"));
    hats["inserts"] = json!([{"id":"slot","latency_frames":0}]);
    let mut keys = track("keys", "Keys", None);
    keys["sends"] = json!([{"id":"wet","tap":"pre","target":"room","gain_db":-9}]);
    serde_json::from_value(json!({
        "file":"fixture.velto","source":"","revision":42,
        "project":{"id":"fixture","id_persisted":true,"title":"Routing","tempo":120,
            "meter":[4,4],"bars":1,"sections":[],"tracks":[
                track("kick", "Low Kick", Some("bus")), hats, track("bus", "Bus", None),
                room, keys, track("other", "Bus", None)
            ]}
    }))
    .unwrap()
}

#[test]
fn choices_exclude_current_output_self_and_all_upstream_tracks() {
    let doc = document();
    let project = doc.project.as_ref().unwrap();
    let bus = &project.tracks[2];
    assert_eq!(
        Mode::Output.choices(project, bus),
        HashSet::from(["other".to_owned()])
    );
    let kick = &project.tracks[0];
    let targets = Mode::Output.choices(project, kick);
    assert!(targets.contains(MASTER));
    assert!(!targets.contains("bus"));
    assert!(!targets.contains("missing"));
    assert_eq!(
        Mode::Output.command(&doc, kick, MASTER),
        Some(json!({
            "op":"edit_track","action":"update","track":"kick","revision":42,"output":"@master"
        }))
    );
    assert!(Mode::Output.command(&doc, kick, "bus").is_none());
}
