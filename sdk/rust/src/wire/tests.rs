use super::{MAX_REPLY_BYTES, call, dispatch, exchange};
use crate::{Context, Field, Handler, Proposal, Result};
use serde_json::{Value, json};

fn request(context: Value) -> Vec<u8> {
    serde_json::to_vec(&json!({"abi":1,"id":"user.test","context":context,"args":{}})).unwrap()
}

fn response(context: Value, handler: Handler) -> Value {
    serde_json::from_slice(&dispatch(&request(context), handler)).unwrap()
}

fn echo(ctx: &Context, _: &mut Proposal<'_>) -> Result<Value> {
    Ok(json!(ctx.id()))
}

#[test]
fn typed_queries_keep_occurrences_and_filtered_event_pages() {
    let context = json!({
        "capabilities":["project.read","selection.read","events.read","transport.read"],
        "revision":17,
        "project":{"id":"p","title":"Sketch","tracks":[{"id":"keys","name":"Keys"}]},
        "transport":{"playing":false,"beat":3.5,"master_gain":-6},
        "selection":{"track":"keys","range":{"start":2,"end":4},"notes":[{
            "id":"a:1","source_id":"n","track":"keys","clip":"a","clip_uid":"placement",
            "pattern":"intro","start":1,"project_start":3,"length":0.25,"midi":62,"velocity":90
        }]},
        "events":{"cursor":7,"page":{
            "cursor":6,"oldest":3,"latest":7,"truncated":true,"rate_limited":false,
            "events":[{"seq":6,"change_id":5,"topic":"ui","origin":"user.test2",
                       "source":"cli","operation":"execute_action","data":{"revision":17}}]
        }}
    });
    let envelope = response(context, |ctx, _| {
        assert_eq!(ctx.revision(), Some(17));
        assert_eq!(ctx.project()?.track("keys")?.name, Some("Keys"));
        assert_eq!(ctx.transport()?.beat, 3.5);
        let selected = ctx.selection()?;
        assert_eq!(selected.notes[0].source_id, "n");
        assert_eq!(selected.notes[0].id, "a:1");
        assert_eq!(selected.range.unwrap().end, 4.0);
        let events = ctx.events()?;
        assert_eq!(events.cursor, 7);
        let page = events.page.unwrap();
        assert_eq!(page.cursor, 6);
        assert!(page.truncated);
        assert_eq!(page.events[0].data, json!({"revision":17}));
        Ok(json!(page.events[0].topic))
    });
    assert_eq!(envelope["reply"]["result"], "ui");
}

#[test]
fn unavailable_data_and_missing_grants_are_distinct() {
    let context = json!({
        "capabilities":["events.read","project.read"],
        "events":{"cursor":7},
        "selection":{"track":"hidden"}
    });
    let envelope = response(context, |ctx, proposal| {
        assert!(ctx.events()?.page.is_none());
        assert!(ctx.project().unwrap_err().contains("unavailable"));
        assert!(ctx.selection().unwrap_err().contains("selection.read"));
        assert!(ctx.field(Field::Selection).is_err());
        assert!(proposal.invoke("velto.play", json!({})).is_err());
        assert!(proposal.invoke("user.other", json!({})).is_err());
        proposal.transaction(|_| Ok(()))?;
        Ok(Value::Null)
    });
    assert!(
        envelope["error"]
            .as_str()
            .unwrap()
            .contains("project.write")
    );
    assert!(envelope.get("reply").is_none());
}

#[test]
fn dedicated_actions_require_their_own_write_grants() {
    for (id, required) in [
        ("velto.edit_mix_snapshot", "project.write"),
        ("velto.edit_track_version", "project.write"),
        ("velto.edit_parameter_macro", "project.write"),
        ("velto.edit_modulation", "project.write"),
        ("velto.edit_vca", "project.write"),
        ("velto.reset_levels", "transport.write"),
        ("user.other", "actions.invoke"),
    ] {
        for grant in ["project.write", "transport.write", "actions.invoke"] {
            let input = request(json!({"capabilities":[grant]}));
            let context: Context = serde_json::from_slice(&input).unwrap();
            let mut proposal = Proposal {
                context: &context,
                reply: Default::default(),
            };
            assert_eq!(
                proposal.invoke(id, json!({})),
                context.require(required),
                "{id} with {grant}"
            );
        }
    }
}

#[test]
fn failed_group_discards_only_its_own_edits() {
    let envelope = response(json!({"capabilities":["project.write"]}), |_, proposal| {
        proposal.transaction(|tx| tx.rename_track("keys", "Keys"))?;
        let rejected = proposal.transaction(|tx| {
            tx.rename_track("other", "Discard")?;
            tx.edit("set_tempo", json!({"revision":17,"tempo":90}))
        });
        assert!(rejected.is_err());
        proposal.transaction(|tx| tx.edit("set_tempo", json!({"tempo":80})))?;
        Ok(Value::Null)
    });
    assert_eq!(
        envelope["reply"]["edits"],
        json!([
            {"op":"edit_track","action":"update","track":"keys","name":"Keys"},
            {"op":"set_tempo","tempo":80}
        ])
    );
}

#[test]
fn edit_budget_is_shared_across_transactions() {
    let envelope = response(json!({"capabilities":["project.write"]}), |_, proposal| {
        proposal.transaction(|tx| {
            for _ in 0..4096 {
                tx.edit("set_tempo", json!({"tempo":90}))?;
            }
            Ok(())
        })?;
        proposal.transaction(|tx| tx.rename_track("keys", "One too many"))?;
        Ok(Value::Null)
    });
    assert!(envelope["error"].as_str().unwrap().contains("4096"));
    assert!(envelope.get("reply").is_none());
}

#[test]
fn actions_and_logs_obey_per_invocation_limits() {
    let envelope = response(
        json!({"capabilities":["transport.write"]}),
        |_, proposal| {
            for _ in 0..64 {
                proposal.invoke("velto.seek", json!({"beat":3}))?;
                proposal.log(&"é".repeat(513));
            }
            assert!(proposal.invoke("velto.stop", json!({})).is_err());
            proposal.log("discarded");
            Ok(Value::Null)
        },
    );
    let reply = &envelope["reply"];
    assert_eq!(reply["actions"].as_array().unwrap().len(), 64);
    assert_eq!(
        reply["actions"][0],
        json!({"id":"velto.seek","arguments":{"beat":3}})
    );
    assert_eq!(reply["logs"].as_array().unwrap().len(), 64);
    assert_eq!(reply["logs"][0].as_str().unwrap().chars().count(), 512);
}

#[test]
fn errors_and_oversized_replies_never_publish_partial_work() {
    let context = json!({"capabilities":["project.write"]});
    let denied = response(context.clone(), |_, proposal| {
        proposal.transaction(|tx| tx.rename_track("keys", "Discard"))?;
        Err("Failed.".into())
    });
    assert_eq!(denied, json!({"abi":1,"ok":false,"error":"Failed."}));
    let large = response(context, |_, proposal| {
        proposal.transaction(|tx| tx.rename_track("keys", "Discard"))?;
        Ok(Value::String("x".repeat(MAX_REPLY_BYTES)))
    });
    assert_eq!(large["ok"], false);
    assert!(large.get("reply").is_none());
}

#[cfg(panic = "unwind")]
#[test]
fn panics_do_not_expose_payloads_or_proposals() {
    let envelope = response(json!({"capabilities":["project.write"]}), |_, proposal| {
        proposal.transaction(|tx| tx.rename_track("keys", "Discard"))?;
        panic!("Private panic payload");
    });
    assert_eq!(
        envelope,
        json!({"abi":1,"ok":false,"error":"Extension panicked."})
    );
}

#[test]
fn malformed_envelopes_are_rejected_before_dispatch() {
    for bytes in [
        &[0xff][..],
        br#"[1,"user.test",{},{}]"#,
        br#"{"abi":2,"id":"user.test","context":{},"args":{}}"#,
        br#"{"abi":1,"id":"user.test","context":{},"args":[]}"#,
        br#"{"abi":1,"id":"user.test","context":[],"args":{}}"#,
        br#"{"abi":1,"id":"velto.test","context":{},"args":{}}"#,
        br#"{"abi":1,"id":"user.test","context":{"capabilities":"*"},"args":{}}"#,
    ] {
        let reply: Value = serde_json::from_slice(&dispatch(bytes, echo)).unwrap();
        assert_eq!(reply["ok"], false);
        assert!(reply.get("reply").is_none());
    }
}

#[test]
fn process_framing_requires_exactly_one_complete_request() {
    let input = request(json!({}));
    let mut frame = (input.len() as u32).to_le_bytes().to_vec();
    frame.extend_from_slice(&input);
    let mut out = Vec::new();
    exchange(frame.as_slice(), &mut out, echo).unwrap();
    let expected = dispatch(&input, echo);
    assert_eq!(out[..4], (expected.len() as u32).to_le_bytes());
    assert_eq!(out[4..], expected);

    let mut extra = frame.clone();
    extra.push(0);
    for invalid in [
        &frame[..3],
        &frame[..frame.len() - 1],
        &extra,
        &[0; 4],
        &u32::MAX.to_le_bytes(),
    ] {
        let mut output = Vec::new();
        assert!(exchange(invalid, &mut output, echo).is_err());
        assert!(output.is_empty());
    }
}

#[test]
fn insufficient_capacity_leaves_output_untouched() {
    let input = request(json!({}));
    let mut out = [0x55; 4];
    // SAFETY: The buffers are valid for the exact sizes passed below.
    let count = unsafe {
        call(
            input.as_ptr(),
            input.len() as u32,
            out.as_mut_ptr(),
            out.len() as u32,
            echo,
        )
    };
    assert_eq!(count, 0);
    assert_eq!(out, [0x55; 4]);
}
