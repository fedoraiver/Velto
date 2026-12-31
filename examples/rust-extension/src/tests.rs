use super::velto_extension_v1;
use serde_json::{Value, json};
use velto_extension_sdk::MAX_REPLY_BYTES;

fn request(args: Value) -> Value {
    let manifest: Value = serde_json::from_str(include_str!("../actions.template.json")).unwrap();
    let entry = &manifest["actions"][0];
    json!({
        "abi": entry["rust"]["abi"], "id": entry["id"], "args": args,
        "context": {
            "revision": 9,
            "capabilities": entry["permissions"],
            "project": {"id":"p", "title":"Sketch", "tracks":[{"id":"keys","name":"Piano"}]},
            "selection": {"track":"keys","tracks":["keys"],"clip":null,"notes":[]}
        }
    })
}

fn invoke(request: &Value) -> Value {
    let input = serde_json::to_vec(request).unwrap();
    let mut output = vec![0; MAX_REPLY_BYTES];
    // SAFETY: Both buffers remain live, disjoint and sized as advertised.
    let written = unsafe {
        velto_extension_v1(
            input.as_ptr(),
            input.len() as u32,
            output.as_mut_ptr(),
            output.len() as u32,
        )
    } as usize;
    assert!((1..=output.len()).contains(&written));
    serde_json::from_slice(&output[..written]).unwrap()
}

#[test]
fn rust_demo_read_needs_no_write_permission() {
    let mut input = request(json!({}));
    input["context"]["capabilities"] = json!(["project.read", "selection.read"]);
    assert_eq!(
        invoke(&input),
        json!({"abi":1, "ok":true, "reply":{
            "result":{"title":"Sketch","selection":input["context"]["selection"]},
            "edits":[], "actions":[], "logs":[]
        }})
    );
}

#[test]
fn rust_demo_rename_proposes_one_previewable_edit() {
    let input = request(json!({"track":"keys", "name":"Rust Keys"}));
    assert_eq!(
        invoke(&input),
        json!({"abi":1, "ok":true, "reply":{
            "result":{"title":"Sketch","selection":input["context"]["selection"]},
            "edits":[{"op":"edit_track", "action":"update", "track":"keys", "name":"Rust Keys"}],
            "actions":[], "logs":[]
        }})
    );
}

#[test]
fn rust_demo_rejects_missing_grants_and_invalid_targets() {
    for permission in ["project.read", "selection.read", "project.write"] {
        let mut input = request(json!({"track":"keys", "name":"Rust Keys"}));
        input["context"]["capabilities"]
            .as_array_mut()
            .unwrap()
            .retain(|grant| grant != permission);
        let response = invoke(&input);
        assert_eq!(response["ok"], false);
        assert!(response["error"].as_str().unwrap().contains(permission));
        assert!(response.get("reply").is_none());
    }
    for args in [
        json!({"track":"keys"}),
        json!({"name":"Keys"}),
        json!({"track":"other","name":"Keys"}),
        json!({"track":"keys","name":"bad\nname"}),
        json!({"track":"keys","name":null}),
        json!({"track":"keys","name":"Keys","project":"elsewhere"}),
    ] {
        let response = invoke(&request(args));
        assert_eq!(response["ok"], false);
        assert!(response.get("reply").is_none());
    }
    let mut input = request(json!({}));
    input["id"] = json!("user.other");
    assert_eq!(invoke(&input)["ok"], false);
}
