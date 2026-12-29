use super::*;
use crate::preferences::click_input;

fn listing() -> Value {
    json!({"ok":true,"result":{"session_id":"first","client_id":"local","participants":[
        {"actor_id":"desktop","actor":"Alex","role":"owner","client_id":"local",
            "tracks":[],"capabilities":["manage"],"following":false},
        {"actor_id":"agent","actor":"Alex","role":"reviewer","client_id":"remote1",
            "tracks":[],"capabilities":["review"],"following":false},
        {"actor_id":"agent","actor":"Alex","role":"reviewer","client_id":"remote2",
            "tracks":[],"capabilities":["review"],"following":false}
    ]}})
}

#[derive(Default)]
struct Page {
    ctx: egui::Context,
    page: Participants,
}

impl Page {
    fn frame(&mut self) -> Option<Value> {
        let mut request = None;
        let doc = crate::arrangement::tests::document().0;
        let mut output = self.ctx.run_ui(Default::default(), |ui| {
            if let Some(command) = self.page.show(ui, &doc, false) {
                assert!(request.replace(command).is_none());
            }
        });
        output.textures_delta.clear();
        request
    }

    fn click(&mut self, label: &str) -> Option<Value> {
        let mut request = None;
        let doc = crate::arrangement::tests::document().0;
        click_input(&self.ctx, label, |ui| {
            if let Some(command) = self.page.show(ui, &doc, false) {
                assert!(request.replace(command).is_none());
            }
        });
        request
    }

    fn connected(reply: Value) -> Self {
        let mut test = Self::default();
        assert!(test.frame().is_none());
        test.page.sync(Some("first"));
        assert_eq!(test.frame(), Some(json!({"op":"list_participants"})));
        assert!(test.frame().is_none());
        test.page.response("list_participants", &reply);
        test
    }
}

#[test]
fn follows_a_different_client_of_the_same_actor_and_stops() {
    let mut reply = listing();
    reply["result"]["client_id"] = json!("remote1");
    let mut test = Page::connected(reply.clone());
    assert_eq!(
        test.click("Follow selection"),
        Some(json!({
            "op":"follow_selection","follow":true,"client_id":"remote2"
        }))
    );
    test.page.response("follow_selection", &json!({"ok":true}));
    assert_eq!(test.frame(), Some(json!({"op":"list_participants"})));
    let me = &mut reply["result"]["participants"][1];
    me["following"] = json!(true);
    me["following_client_id"] = json!("remote2");
    test.page.response("list_participants", &reply);
    assert_eq!(
        test.click("Stop following"),
        Some(json!({"op":"follow_selection","follow":false}))
    );
}

#[test]
fn clearing_the_last_capability_is_an_explicit_override() {
    let mut test = Page::connected(listing());
    assert_eq!(test.click("Edit access"), None);
    assert_eq!(test.click("Review proposals"), None);
    assert_eq!(
        test.click("Apply access"),
        Some(json!({
            "op":"set_participant","actor_id":"agent","role":"reviewer","tracks":[],"capabilities":[]
        }))
    );
    test.page.response("set_participant", &json!({"ok":true}));
    assert_eq!(test.frame(), Some(json!({"op":"list_participants"})));
}

#[test]
fn role_defaults_and_empty_or_missing_track_scopes_stay_distinct() {
    let mut test = Page::connected(listing());
    for label in ["Edit access", "Contributor", "Entire project"] {
        assert_eq!(test.click(label), None);
    }
    assert_eq!(test.click("Apply access"), None);
    assert_eq!(test.click("Keys · keys"), None);
    assert_eq!(
        test.click("Apply access"),
        Some(json!({
            "op":"set_participant","actor_id":"agent","role":"contributor","tracks":["keys"]
        }))
    );
    let mut reply = listing();
    reply["result"]["participants"][1]["tracks"] = json!(["gone"]);
    reply["result"]["participants"][2]["tracks"] = json!(["gone"]);
    let mut test = Page::connected(reply);
    assert_eq!(test.click("Edit access"), None);
    assert_eq!(test.click("Apply access"), None);
    assert_eq!(test.click("Revoked"), None);
    assert_eq!(
        test.click("Apply access"),
        Some(json!({
            "op":"set_participant","actor_id":"agent","role":"revoked","tracks":[]
        }))
    );
}

#[test]
fn a_disconnect_or_foreign_reply_cannot_transfer_a_draft() {
    let mut test = Page::connected(listing());
    assert_eq!(test.click("Edit access"), None);
    test.page.sync(Some("first"));
    assert_eq!(test.page.draft.as_ref().unwrap().actor_id(), "agent");
    test.page.sync(None);
    assert!(test.page.draft.is_none() && test.page.roster.is_none());
    test.page.sync(Some("next"));
    assert_eq!(test.frame(), Some(json!({"op":"list_participants"})));
    test.page.response("list_participants", &listing());
    assert!(test.page.error.is_some() && test.page.roster.is_none());
    assert!(test.frame().is_none());
}

#[test]
fn invalid_or_revoked_caller_cannot_use_the_roster() {
    for (key, value) in [("client_id", json!("remote1")), ("role", json!("revoked"))] {
        let mut reply = listing();
        reply["result"]["participants"][0][key] = value;
        let test = Page::connected(reply);
        assert!(test.page.error.is_some() && test.page.roster.is_none());
    }
}
