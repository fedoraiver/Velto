use super::*;
use crate::{format, session::Session};
use serde_json::{Value, json};

const SOURCE: &str = r#"velto 1 id chain
title "Processors"
tempo 120
meter 4/4
bars 2
track keys "Keys"
  midi_processor  shift   transpose 12 // octave
  sound triangle // keep
  midi_processor soft velocity 75 -2// touch
  output bus
end
track bus "Bus"
  midi_processor shift transpose -1 bypass
end
finish"#;

#[test]
fn midi_chain_text_preserves_comments_whitespace_scope_and_row_identity() {
    let original = SOURCE.replace('\n', "\r\n");
    let project = format::parse(&original).unwrap();
    let mut chain = project.tracks[0].midi_chain.clone();
    assert_eq!(
        set(&project, &original, "keys", &chain).unwrap().source,
        original
    );
    chain.swap(0, 1);
    chain[0].bypassed = true;
    chain.insert(
        1,
        Processor {
            id: "wheel".into(),
            bypassed: false,
            operation: Operation::ScaleCc {
                controller: 11,
                percent: 50,
            },
        },
    );
    let edited = set(&project, &original, "keys", &chain).unwrap();
    assert!(edited.select.is_none());
    let source = edited.source;
    assert!(source.contains(concat!(
        "  midi_processor soft velocity 75 -2 bypass// touch\r\n",
        "  sound triangle // keep\r\n",
        "    midi_processor wheel scale_cc 11 50\r\n",
        "  midi_processor  shift   transpose 12 // octave\r\n",
        "  output bus\r\n"
    )));
    let p = format::parse(&source).unwrap();
    assert_eq!(p.tracks[0].midi_chain, chain);
    assert_eq!(p.tracks[1].midi_chain, project.tracks[1].midi_chain);
    let clear = set(&p, &source, "keys", &[]).unwrap().source;
    assert!(clear.contains("// touch\r\n  sound triangle // keep\r\n"));
    assert!(clear.contains("// octave\r\n  output bus\r\n"));
    let cleared = format::parse(&clear).unwrap();
    assert!(cleared.tracks[0].midi_chain.is_empty());
    assert!(set(&p, &source, "missing", &[]).is_err());
}

#[test]
fn midi_chain_parser_rejects_unsafe_controllers_duplicates_and_trailing_arguments() {
    for row in [
        "shift velocity 50 0",
        "fx scale_cc 64 0",
        "fx scale_cc 123 100 bypass",
        "fx transpose -128",
        "fx transpose 4 off",
        "fx velocity 101",
        "fx velocity 201 0",
        "fx scale_cc 1 75 bypass bypass",
        "fx send other",
    ] {
        let source = SOURCE.replace("output bus", &format!("midi_processor {row}"));
        assert!(format::parse(&source).is_err(), "{row}");
    }
}

#[test]
fn midi_chain_revision_and_history_restore_the_exact_source() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("chain.velto");
    let original = SOURCE.replace('\n', "\r\n");
    std::fs::write(&path, &original).unwrap();
    let mut session = Session::open(path.clone(), directory.path().join("test.json"));
    let mut send = |request: Value| -> Value {
        let cmd = serde_json::from_value(request).unwrap();
        serde_json::from_str(&session.dispatch_from(1, cmd, "client")).unwrap()
    };
    let before = send(json!({"op":"source"}));
    let rev = before["result"]["revision"].as_u64().unwrap();
    let edit = json!({"op":"set_midi_chain","track":"keys","revision":rev,"processors":[]});
    assert_eq!(send(edit.clone())["ok"], true);
    let saved = std::fs::read_to_string(&path).unwrap();
    let cleared = format::parse(&saved).unwrap();
    assert!(cleared.tracks[0].midi_chain.is_empty());
    assert_eq!(send(edit)["ok"], false);
    assert_eq!(send(json!({"op":"undo","revision":rev+1}))["ok"], true);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
    assert_eq!(send(json!({"op":"redo","revision":rev+2}))["ok"], true);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), saved);
}

#[test]
fn midi_chain_action_query_and_transaction_share_one_ordered_chain() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("chain.velto");
    std::fs::write(&path, SOURCE).unwrap();
    let mut session = Session::open(path.clone(), directory.path().join("test.json"));
    let mut send = |request: Value| -> Value {
        let cmd = serde_json::from_value(request).unwrap();
        serde_json::from_str(&session.dispatch_from(1, cmd, "mcp")).unwrap()
    };
    let read = json!({"op":"query","entity":"tracks","fields":["id","midi_chain"]});
    let result = send(read.clone());
    let revision = result["result"]["revision"].as_u64().unwrap();
    let mut chain = result["result"]["items"][0]["midi_chain"].clone();
    chain.as_array_mut().unwrap().reverse();
    let args = json!({"track":"keys","processors":chain,"revision":revision});
    let action = json!({"op":"execute_action","id":"velto.set_midi_chain","arguments":args});
    let response = send(action.clone());
    assert_eq!(response["ok"], true, "{response}");
    assert_eq!(
        send(read.clone())["result"]["items"][0]["midi_chain"],
        chain
    );
    assert_eq!(send(action)["ok"], false);
    let clear = json!({"op":"set_midi_chain","track":"keys","processors":[]});
    let denied = json!({"op":"midi_console","action":"connect","input":"x",
        "output":"y","protocol":"mackie_control"});
    let mut batch = json!({"op":"transaction","revision":revision+1,"edits":[clear,denied]});
    assert_eq!(send(batch.clone())["ok"], false);
    assert_eq!(
        send(read.clone())["result"]["items"][0]["midi_chain"],
        chain
    );
    batch["edits"][1] = json!({"op":"set_track","track":"keys","gain":-9});
    batch["op"] = json!("preview_transaction");
    assert_eq!(send(batch.clone())["ok"], true);
    assert_eq!(send(read.clone())["result"]["revision"], revision + 1);
    batch["op"] = json!("transaction");
    assert_eq!(send(batch)["ok"], true);
    assert_eq!(
        send(read.clone())["result"]["items"][0]["midi_chain"],
        json!([])
    );
    assert_eq!(send(json!({"op":"undo","revision":revision+2}))["ok"], true);
    assert_eq!(send(read)["result"]["items"][0]["midi_chain"], chain);
    assert_eq!(send(json!({"op":"undo","revision":revision+3}))["ok"], true);
    assert_eq!(std::fs::read_to_string(path).unwrap(), SOURCE);
}
