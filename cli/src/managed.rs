//! One client per bound session until unbind, disconnect or stdio exit.
//! The manager only resolves an explicit ID. Never reconnect or replay a command.
mod create;
pub(crate) use create::CreationRoots;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use velto_protocol::{
    build_info,
    manager::{self, Endpoint},
};

type Socket = Box<dyn FnMut(Value) -> Result<Value, String>>;

struct Binding {
    socket: Socket,
    project: String,
    actor_id: String,
    client_id: String,
}

impl Binding {
    fn matches_participants(&self, result: &Value) -> bool {
        if result
            .get("client_id")
            .is_some_and(|id| id != &self.client_id)
        {
            return false;
        }
        let Some(rows) = result["participants"].as_array() else {
            return false;
        };
        let mut clients = BTreeSet::new();
        let mut found = false;
        for row in rows {
            let Some(client) = row["client_id"].as_str() else {
                return false;
            };
            if row.get("credential").is_some()
                || client.trim().is_empty()
                || !clients.insert(client)
            {
                return false;
            }
            if client == self.client_id {
                found = row["actor_id"] == self.actor_id;
            }
        }
        found
    }
}

#[derive(Default)]
pub(crate) struct Sessions {
    sockets: BTreeMap<String, Binding>,
    roots: CreationRoots,
}

fn error(code: &str, message: impl AsRef<str>) -> Value {
    json!({"ok":false,"code":code,"error":message.as_ref()})
}

fn valid_participant(row: &Value, returning: bool) -> bool {
    let nonempty = |v: &Value| v.as_str().is_some_and(|s| !s.trim().is_empty());
    if !nonempty(&row["actor_id"])
        || !nonempty(&row["client_id"])
        || row
            .get("workspace")
            .is_some_and(|v| !matches!(v.as_str(), Some("shared" | "independent")))
        || row["following"] != false
        || !row["following_client_id"].is_null()
        || !row["tracks"]
            .as_array()
            .is_some_and(|tracks| tracks.iter().all(nonempty))
        || !row["capabilities"]
            .as_array()
            .is_some_and(|caps| caps.iter().all(nonempty))
    {
        return false;
    }
    if returning {
        row.get("credential").is_none()
            && matches!(
                row["role"].as_str(),
                Some("owner" | "editor" | "contributor" | "reviewer" | "viewer")
            )
    } else {
        row["role"] == "viewer"
            && row["tracks"] == json!([])
            && row["capabilities"] == json!([])
            && manager::valid_credential(&row["credential"])
    }
}

pub(crate) fn manage(request: Value) -> Value {
    manager::request_envelope(request).unwrap_or_else(|message| error("manager", message))
}

// The engine enforces roles and track scopes. Keep desktop authority, actions,
// device access, file transfers and project switching out of this bridge.
fn agent_operation(op: &str) -> bool {
    !manager::is_operation(op)
        && !op.contains('.')
        && !matches!(
            op,
            "bind_session"
                | "unbind_session"
                | "manage_session"
                | "execute_action"
                | "open_project"
                | "new_project"
                | "new_from_template"
                | "save_copy"
                | "collect_project"
                | "pack_project"
                | "recover_backup"
                | "save_template"
                | "relink_media_link"
                | "import_midi"
                | "import_midi_controls"
                | "export_midi"
                | "export_wav"
                | "queue_exports"
                | "retry_export"
                | "consolidate"
                | "freeze_track"
                | "prepare_media"
                | "scan_plugin"
                | "cancel_plugin_scan"
                | "discover_plugins"
                | "control_plugin_host"
                | "control_plugin_editor"
                | "set_plugin_paths"
                | "set_settings"
                | "configure_audio"
                | "set_audio_input"
                | "audio_recording"
                | "connect_midi_port"
                | "disconnect_midi_port"
                | "midi_console"
        )
}

impl Sessions {
    pub(crate) fn for_mcp(roots: CreationRoots) -> Self {
        Self {
            roots,
            ..Self::default()
        }
    }

    pub(crate) fn binding_count(&self) -> usize {
        self.sockets.len()
    }

    pub(crate) fn request(&mut self, request: Value, source: &'static str) -> Value {
        if source == "mcp" && request["op"] == "open_session" {
            return self.roots.open(request, manage);
        }
        self.route(request, manage, |endpoint| {
            let mut client = endpoint.connect(source)?;
            Ok(Box::new(move |request| client.request(request)))
        })
    }

    fn route(
        &mut self,
        mut request: Value,
        manage: impl FnOnce(Value) -> Value,
        connect: impl FnOnce(Endpoint) -> Result<Socket, String>,
    ) -> Value {
        let Some(op) = request["op"].as_str().filter(|s| !s.trim().is_empty()) else {
            return error("bad_request", "Expected a command with an op.");
        };
        if manager::is_operation(op) {
            let close = op == "close_session";
            let id = request["session_id"].as_str().map(str::to_owned);
            let reply = manage(request);
            if close
                && reply["ok"] == true
                && let Some(id) = id
            {
                self.sockets.remove(&id);
            }
            return reply;
        }
        let Some(id) = request["session_id"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
        else {
            return error(
                "bad_request",
                "Specify session_id on every managed command.",
            );
        };
        if op == "bind_session" {
            return self.bind(id, &request, manage, connect);
        }
        if request.get("credential").is_some() {
            return error("bad_request", "Only bind_session accepts a credential.");
        }
        if request.get("workspace").is_some() {
            return error("bad_request", "Choose a workspace only on bind_session.");
        }
        if op == "unbind_session" {
            if request.as_object().unwrap().len() != 2 {
                return error("bad_request", "unbind_session takes only session_id.");
            }
            // Dropping this socket releases only its participant. The manager
            // still checks all participants on a separate close_session call.
            if self.sockets.remove(id).is_none() {
                return unbound();
            }
            return json!({"ok":true,"result":{"session_id":id,"unbound":true}});
        }
        if !agent_operation(op) {
            return error("forbidden", "Unavailable to a managed agent.");
        }
        let id = id.to_owned();
        request.as_object_mut().unwrap().remove("session_id");
        self.call(&id, request)
    }

    fn bind(
        &mut self,
        id: &str,
        request: &Value,
        manage: impl FnOnce(Value) -> Value,
        connect: impl FnOnce(Endpoint) -> Result<Socket, String>,
    ) -> Value {
        if self.sockets.contains_key(id) {
            return error(
                "conflict",
                "Already bound. Use a separate client for another actor.",
            );
        }
        let Some(actor) = request["actor"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return error("bad_request", "Specify a nonempty actor display name.");
        };
        let credential = request.get("credential");
        let workspace = request.get("workspace");
        if workspace.is_some_and(|v| !matches!(v.as_str(), Some("shared" | "independent"))) {
            return error("bad_request", "Expected workspace shared or independent.");
        }
        if credential.is_some_and(|v| !manager::valid_credential(v))
            || request.as_object().unwrap().len()
                != 3 + usize::from(credential.is_some()) + usize::from(workspace.is_some())
        {
            return error(
                "bad_request",
                "Expected session_id, actor, optional workspace and optional 64-character lowercase hexadecimal credential.",
            );
        }
        let listing = manage(json!({"op":"list_sessions"}));
        if listing["ok"] != true {
            return listing;
        }
        let Some(rows) = listing["result"]["sessions"].as_array() else {
            return error("manager", "Invalid session list.");
        };
        let mut matches = rows.iter().filter(|row| row["session_id"] == id);
        let Some(row) = matches.next() else {
            return error(
                "session_mismatch",
                "Unknown session_id. Check list_sessions and bind_session again.",
            );
        };
        if matches.next().is_some() || row["build"] != build_info() {
            return error(
                "session_mismatch",
                "Ambiguous session_id or incompatible engine build.",
            );
        }
        let Some(endpoint) = Endpoint::from_row(row) else {
            return error("manager", "Invalid session port or process ID.");
        };
        let Some(project) = row["project"]
            .as_str()
            .filter(|s| manager::is_package_path(s))
        else {
            return error(
                "session_mismatch",
                "Expected an absolute session package path.",
            );
        };
        let mut socket = match connect(endpoint) {
            Ok(socket) => socket,
            Err(e) => return disconnected(e),
        };
        let mut bind = json!({"op":"bind_session","session_id":id,"actor":actor});
        if let Some(workspace) = workspace {
            bind["workspace"] = workspace.clone();
        }
        if let Some(credential) = credential {
            // A manager listing can go stale before connect. Probe this same
            // socket before handing it a persistent bearer credential.
            let probe = match socket(json!({"op":"describe"})) {
                Ok(probe) => probe,
                Err(e) => return disconnected(e),
            };
            if probe["ok"] != true
                || probe["result"]["session_id"] != id
                || probe["result"]["project"] != project
            {
                return error(
                    "session_mismatch",
                    "The endpoint no longer matches the selected session.",
                );
            }
            bind["credential"] = credential.clone();
        }
        let reply = match socket(bind) {
            Ok(reply) => reply,
            Err(_) => return disconnected("Bind failed".into()),
        };
        if reply["ok"] == false {
            return error(
                reply["code"].as_str().unwrap_or("denied"),
                "The engine refused the binding.",
            );
        }
        let participant = &reply["result"];
        if reply["ok"] != true
            || participant["session_id"] != id
            || participant["project"] != project
            || participant["actor"] != actor
            || !valid_participant(participant, credential.is_some())
        {
            return error(
                "session_mismatch",
                "Unexpected session, project or participant. Check list_sessions and bind_session again.",
            );
        }
        self.sockets.insert(
            id.to_owned(),
            Binding {
                socket,
                project: project.to_owned(),
                actor_id: participant["actor_id"].as_str().unwrap().to_owned(),
                client_id: participant["client_id"].as_str().unwrap().to_owned(),
            },
        );
        reply
    }

    fn call(&mut self, id: &str, mut request: Value) -> Value {
        let Some(binding) = self.sockets.get_mut(id) else {
            return unbound();
        };
        if matches!(request["op"].as_str(), Some("undo" | "redo"))
            && !request["transaction_id"].is_u64()
        {
            return error(
                "bad_request",
                "Pass transaction_id from status.undo_id for undo or status.redo_id for redo.",
            );
        }
        if request["op"] == "set_snapshot_tag" && request.get("commit").is_none() {
            return error(
                "bad_request",
                "Pass a commit ID or explicit null to delete a tag.",
            );
        }
        // An undo selector can narrow a request to the caller, never switch identities.
        if request["op"] == "undo_change" && request["actor"] == binding.actor_id {
            request.as_object_mut().unwrap().remove("actor");
        }
        if request.get("actor").is_some()
            || (request.get("actor_id").is_some() && request["op"] != "set_participant")
            || (request.get("client_id").is_some() && request["op"] != "follow_selection")
        {
            return error("bad_request", "The binding determines the caller.");
        }
        let listing = request["op"] == "list_participants";
        let reply = match (binding.socket)(request) {
            Ok(reply) if reply["ok"].is_boolean() => reply,
            result => {
                self.sockets.remove(id);
                return disconnected(
                    result
                        .err()
                        .unwrap_or_else(|| "Invalid engine reply".into()),
                );
            }
        };
        let result = &reply["result"];
        if reply["code"] == "session_mismatch"
            || reply["code"] == "stale_session"
            || reply["result"]
                .get("session_id")
                .is_some_and(|actual| actual != id)
            || result
                .get("project")
                .and_then(Value::as_str)
                .is_some_and(|path| path != binding.project)
            || result.get("credential").is_some()
            || (listing
                && reply["ok"] == true
                && (result["session_id"] != id || !binding.matches_participants(result)))
        {
            self.sockets.remove(id);
            return error(
                "session_mismatch",
                "Session changed. Check list_sessions and bind_session again before continuing.",
            );
        }
        reply
    }

    // The build is common but the visible commands can differ by grant. The
    // target engine rechecks authority on every actual call.
    pub(crate) fn catalog(&mut self) -> Value {
        let id = json!({"type":"string","minLength":1,"description":"Exact ID returned by list_sessions or open_session."});
        let mut tools = vec![
            tool(
                "list_sessions",
                "List managed projects and their session IDs.",
                json!({}),
                &[],
            ),
            tool(
                "open_session",
                "Open or reuse a .veltopack session.",
                json!({
                    "project":{"type":"string","description":"Absolute path to the outer .veltopack file."},
                    "desktop":{"type":"boolean"}
                }),
                &["project", "desktop"],
            ),
            tool(
                "show_session",
                "Show the desktop for this session.",
                json!({"session_id":id}),
                &["session_id"],
            ),
            tool(
                "close_session",
                "Ask the manager to close an idle session. Unbind first if connected.",
                json!({"session_id":id}),
                &["session_id"],
            ),
            tool(
                "bind_session",
                "Join as a new viewer or authenticate with your private credential. Save any issued credential privately. Refresh tools/list and pass session_id on every call.",
                json!({
                    "session_id":id, "actor":{"type":"string","minLength":1,"description":"Display name only. The engine assigns actor_id."},
                    "credential":{"type":"string","pattern":"^[0-9a-f]{64}$","writeOnly":true},
                    "workspace":{"type":"string","enum":["shared","independent"],
                        "description":"Choose per connection. Owners and Editors with direct editing access default to shared. Others work independently. Check draft_status for the effective workspace and can_save."}
                }),
                &["session_id", "actor"],
            ),
        ];
        if self.roots.enabled() {
            tools[1]["description"] = json!(
                "Open or reuse a .veltopack session. To create a new package in a locally approved directory, use desktop:false, create:true and claim_owner:true. Bind with the returned private credential."
            );
            let fields = &mut tools[1]["inputSchema"]["properties"];
            fields["create"] = json!({"type":"boolean","default":false});
            fields["claim_owner"] = json!({"type":"boolean","default":false});
        }
        if !self.sockets.is_empty() {
            tools.push(tool(
                "unbind_session",
                "Release only this client's connection to the specified session. This does not close the session.",
                json!({"session_id":id}),
                &["session_id"],
            ));
        }
        let mut seen = BTreeSet::new();
        for bound in self.sockets.keys().cloned().collect::<Vec<_>>() {
            let mut response = self.call(&bound, json!({"op":"describe"}));
            if response["ok"] != true {
                return response;
            }
            let Some(descriptors) = response["result"]["tools"].as_array_mut() else {
                return error("bad_catalog", "Missing engine tool catalog.");
            };
            for mut descriptor in descriptors.drain(..) {
                let Some(name) = descriptor["name"]
                    .as_str()
                    .filter(|s| agent_operation(s))
                    .map(str::to_owned)
                else {
                    continue;
                };
                let schema = &mut descriptor["inputSchema"];
                if !schema["properties"].is_object()
                    || schema["properties"].get("session_id").is_some()
                {
                    continue;
                }
                schema["properties"]["session_id"] = id.clone();
                if schema.get("required").is_none() {
                    schema["required"] = json!([]);
                }
                let guard = match name.as_str() {
                    "undo" | "redo" => Some("transaction_id"),
                    "set_snapshot_tag" => Some("commit"),
                    _ => None,
                };
                if let Some(key) = guard {
                    let Some(field) = schema["properties"][key].as_object_mut() else {
                        continue;
                    };
                    // Require an explicit choice. Only a tag target can be null (deletion).
                    field.remove("default");
                    if key == "transaction_id" {
                        field.insert("type".into(), json!("integer"));
                    }
                }
                if let Some(required) = schema["required"].as_array_mut() {
                    if let Some(key) = guard
                        && !required.iter().any(|item| item == key)
                    {
                        required.push(json!(key));
                    }
                    required.push(json!("session_id"));
                    if seen.insert(name) {
                        tools.push(descriptor);
                    }
                }
            }
        }
        json!({"ok":true,"result":{"tools":tools}})
    }
}

fn unbound() -> Value {
    error(
        "session_mismatch",
        "Call bind_session for this session_id first.",
    )
}

fn disconnected(cause: String) -> Value {
    error(
        "transport",
        format!(
            "{cause}. Outcome unknown. Call bind_session again and check state before retrying."
        ),
    )
}

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({"name":name,"description":description,"inputSchema":{
        "type":"object","properties":properties,"required":required,"additionalProperties":false
    }})
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, rc::Rc};

    const PROJECT_A: &str = if cfg!(windows) {
        r"C:\Music\A.veltopack"
    } else {
        "/music/A.veltopack"
    };
    const PROJECT_B: &str = if cfg!(windows) {
        r"C:\Music\B.veltopack"
    } else {
        "/music/B.veltopack"
    };

    fn listing(request: Value) -> Value {
        assert_eq!(request, json!({"op":"list_sessions"}));
        json!({"ok":true,"result":{"sessions":[
            {"session_id":"a","project":PROJECT_A,"port":41,"pid":501,"build":build_info()},
            {"session_id":"b","project":PROJECT_B,"port":42,"pid":502,"build":build_info()}
        ]}})
    }

    fn bind(id: &str) -> Value {
        json!({"op":"bind_session","session_id":id,"actor":"Reviewer"})
    }

    fn participant(id: &str, project: &str) -> Value {
        json!({"ok":true,"result":{"session_id":id,"project":project,"actor":"Reviewer",
            "actor_id":format!("actor-{id}"),"client_id":format!("client-{id}"),
            "credential":"a".repeat(64),"role":"viewer","tracks":[],"capabilities":[],"following":false}})
    }

    fn local(sessions: &mut Sessions, request: Value) -> Value {
        sessions.route(
            request,
            |_| panic!("unexpected discovery"),
            |_| panic!("unexpected connection"),
        )
    }

    #[test]
    fn routes_only_to_the_explicit_binding_and_never_replays_after_timeout() {
        let mut sessions = Sessions::default();
        let writes = Rc::new(Cell::new(0));
        for (id, project, port) in [("a", PROJECT_A, 41), ("b", PROJECT_B, 42)] {
            let count = writes.clone();
            let reply = sessions.route(bind(id), listing, |actual| {
                assert_eq!(actual.port(), port);
                let mut first = true;
                Ok(Box::new(move |request: Value| {
                    if first {
                        first = false;
                        assert_eq!(request, bind(id));
                        return Ok(participant(id, project));
                    }
                    assert!(request.get("session_id").is_none());
                    match request["op"].as_str().unwrap() {
                        "list_participants" => Ok(json!({"ok":true,"result":{"session_id":id,
                            "participants":[{"actor_id":format!("actor-{id}"),"client_id":format!("client-{id}")}]}})),
                        "follow_selection" => {
                            assert_eq!(request, json!({"op":"follow_selection","follow":true}));
                            Ok(error("forbidden", "Denied"))
                        }
                        "propose_transaction" if id == "a" => {
                            count.set(count.get() + 1);
                            Err("timed out".into())
                        }
                        _ => panic!("unexpected request {request}"),
                    }
                }))
            });
            assert_eq!(reply, participant(id, project));
        }
        assert_eq!(local(&mut sessions, bind("a"))["code"], "conflict");
        for request in [
            json!({"op":"list_participants"}),
            json!({"op":"list_participants","session_id":"missing"}),
            json!({"op":"manage_session","session_id":"a"}),
            json!({"op":"set_participant","session_id":"b","credential":"x"}),
            json!({"op":"open_project","session_id":"a"}),
            json!({"op":"execute_action","session_id":"a"}),
        ] {
            assert_eq!(local(&mut sessions, request)["ok"], false);
        }
        assert_eq!(
            local(
                &mut sessions,
                json!({"op":"follow_selection","session_id":"a","follow":true})
            )["code"],
            "forbidden"
        );
        let write = json!({"op":"propose_transaction","session_id":"a","revision":1,"edits":[]});
        let failure = local(&mut sessions, write.clone());
        assert!(failure["error"].as_str().unwrap().contains("bind_session"));
        assert_eq!(local(&mut sessions, write)["code"], "session_mismatch");
        assert_eq!(writes.get(), 1);
        assert_eq!(
            local(
                &mut sessions,
                json!({"op":"list_participants","session_id":"b"})
            )["result"]["session_id"],
            "b"
        );
    }

    #[test]
    fn workspace_is_selected_per_binding_and_never_per_command() {
        let mut sessions = Sessions::default();
        for invalid in [json!(null), json!(false), json!("private"), json!("")] {
            let mut request = bind("a");
            request["workspace"] = invalid;
            assert_eq!(local(&mut sessions, request)["code"], "bad_request");
        }
        let mut request = bind("a");
        request["workspace"] = json!("independent");
        let expected = request.clone();
        let bound = sessions.route(request, listing, |_| {
            Ok(Box::new(move |request| {
                assert_eq!(request, expected);
                Ok(participant("a", PROJECT_A))
            }))
        });
        assert_eq!(bound["ok"], true);
        let change = json!({"op":"draft_status","session_id":"a","workspace":"shared"});
        assert_eq!(local(&mut sessions, change)["code"], "bad_request");
        let unbind = json!({"op":"unbind_session","session_id":"a"});
        assert_eq!(local(&mut sessions, unbind)["ok"], true);

        for workspace in ["shared", "independent"] {
            let mut resume = bind("a");
            resume["workspace"] = json!(workspace);
            resume["credential"] = json!("b".repeat(64));
            let expected = resume.clone();
            let bound = sessions.route(resume, listing, |_| {
                let mut probed = false;
                Ok(Box::new(move |request| {
                    if !probed {
                        probed = true;
                        assert_eq!(request, json!({"op":"describe"}));
                        return Ok(json!({"ok":true,"result":{"session_id":"a","project":PROJECT_A}}));
                    }
                    assert_eq!(request, expected);
                    Ok(json!({"ok":true,"result":{"session_id":"a","project":PROJECT_A,
                        "actor":"Reviewer","actor_id":"actor-a","client_id":"editor","role":"editor",
                        "capabilities":["edit","save"],"tracks":[],"following":false,"workspace":workspace}}))
                }))
            });
            assert_eq!(bound["result"]["workspace"], workspace);
            let unbind = json!({"op":"unbind_session","session_id":"a"});
            assert_eq!(local(&mut sessions, unbind)["ok"], true);
        }
    }

    #[test]
    fn workspace_history_requires_explicit_stack_ids_and_preserves_conflicts() {
        let mut sessions = Sessions::default();
        let calls = [
            json!({"op":"list_transactions"}),
            json!({"op":"undo","revision":8,"transaction_id":41}),
            json!({"op":"redo","revision":9,"transaction_id":41}),
            json!({"op":"list_commits"}),
            json!({"op":"revert_transaction","revision":10,"transaction_id":40,"preview":true}),
            json!({"op":"revert_commit","revision":10,"commit":"base","preview":false,
                "resolutions":{"a":"current","b":"original","c":{"manual":"text"}}}),
            json!({"op":"set_snapshot_tag","name":"review","commit":null}),
            json!({"op":"restore_snapshot","revision":11,"commit":"base","preview":true}),
        ];
        let mut expected = calls.clone().into_iter();
        let bound = sessions.route(bind("a"), listing, |_| {
            Ok(Box::new(move |request| {
                if request == bind("a") {
                    return Ok(participant("a", PROJECT_A));
                }
                assert_eq!(Some(request.clone()), expected.next());
                if request["op"] == "revert_commit" {
                    return Ok(error("conflict", "Workspace changed."));
                }
                Ok(json!({"ok":true,"result":{}}))
            }))
        });
        assert_eq!(bound["ok"], true);
        let missing = json!({"op":"set_snapshot_tag","session_id":"a","name":"review"});
        assert_eq!(local(&mut sessions, missing)["code"], "bad_request");
        for op in ["undo", "redo"] {
            let mut request = json!({"op":op,"revision":8,"session_id":"a"});
            assert_eq!(local(&mut sessions, request.clone())["code"], "bad_request");
            for id in [json!(null), json!(-1), json!("41"), json!(1.5)] {
                request["transaction_id"] = id;
                assert_eq!(local(&mut sessions, request.clone())["code"], "bad_request");
            }
        }
        for mut request in calls {
            request["session_id"] = json!("a");
            let conflict = request["op"] == "revert_commit";
            let response = local(&mut sessions, request);
            if conflict {
                assert_eq!(response["code"], "conflict");
            } else {
                assert_eq!(response["ok"], true);
            }
        }
    }

    #[test]
    fn draft_commands_use_only_the_bound_socket_and_preserve_engine_denials() {
        let mut sessions = Sessions::default();
        let save = json!({"op":"save_package","session_id":"a","revision":7});
        assert_eq!(
            local(&mut sessions, save.clone())["code"],
            "session_mismatch"
        );
        let commands = [
            json!({"op":"draft_status"}),
            json!({"op":"shared_snapshot"}),
            json!({"op":"sync_workspace","revision":7,"preview":true}),
            json!({"op":"set_participant","actor_id":"peer","role":"editor","capabilities":["edit","save"]}),
            json!({"op":"transaction","revision":7,"edits":[],"name":"Review"}),
            json!({"op":"keep_draft","revision":7}),
            json!({"op":"submit_draft","revision":7,"title":"Review"}),
            json!({"op":"update_draft_proposal","revision":7,"proposal_id":"p","version":1,"title":"Next"}),
            json!({"op":"withdraw_draft_proposal","revision":7,"proposal_id":"p","version":2}),
            json!({"op":"resolve_proposal","revision":7,"proposal_id":"q","version":2,"accept":false}),
            json!({"op":"save_package","revision":7,"message":"Reviewed"}),
            json!({"op":"discard_draft","revision":7}),
            json!({"op":"undo_change","revision":7}),
        ];
        let mut expected = commands.clone().into_iter();
        let bound = sessions.route(bind("a"), listing, |_| {
            Ok(Box::new(move |request| {
                if request == bind("a") {
                    return Ok(participant("a", PROJECT_A));
                }
                if request == json!({"op":"save_package","revision":7}) {
                    return Ok(error("denied", "Cannot publish."));
                }
                assert_eq!(Some(request), expected.next());
                Ok(json!({"ok":true,"result":{}}))
            }))
        });
        assert_eq!(bound["ok"], true);
        for key in ["actor", "actor_id", "client_id", "credential"] {
            let mut spoof = save.clone();
            spoof[key] = json!("other");
            assert_eq!(local(&mut sessions, spoof)["code"], "bad_request");
        }
        assert_eq!(local(&mut sessions, save)["code"], "denied");
        for mut request in commands {
            request["session_id"] = json!("a");
            if request["op"] == "undo_change" {
                request["actor"] = json!("other");
                assert_eq!(local(&mut sessions, request.clone())["code"], "bad_request");
                request["actor"] = json!("actor-a");
            }
            assert_eq!(local(&mut sessions, request)["ok"], true);
        }
    }

    #[test]
    fn managed_catalog_exposes_draft_commands_after_binding_only() {
        let mut sessions = Sessions::default();
        let initial = sessions.catalog();
        let names = [
            "draft_status",
            "shared_snapshot",
            "keep_draft",
            "discard_draft",
            "submit_draft",
            "save_package",
            "undo",
            "redo",
            "list_transactions",
            "list_commits",
            "set_snapshot_tag",
        ];
        let bound = sessions.route(bind("a"), listing, |_| {
            Ok(Box::new(move |request| {
                if request == bind("a") {
                    return Ok(participant("a", PROJECT_A));
                }
                assert_eq!(request, json!({"op":"describe"}));
                let mut tools = names
                    .map(|name| match name {
                        "draft_status" | "shared_snapshot" | "list_transactions" | "list_commits" => {
                            tool(name, "Read", json!({}), &[])
                        }
                        "undo" | "redo" => tool(
                            name,
                            "History",
                            json!({"revision":{},"transaction_id":{"type":["integer","null"],"minimum":0,"default":null}}),
                            &["revision"],
                        ),
                        "set_snapshot_tag" => tool(
                            name,
                            "Tag",
                            json!({"name":{},"commit":{"type":["string","null"],"default":null}}),
                            &["name"],
                        ),
                        "submit_draft" => tool(
                            name,
                            "Submit",
                            json!({"revision":{},"title":{}}),
                            &["revision", "title"],
                        ),
                        _ => tool(name, "Write", json!({"revision":{}}), &["revision"]),
                    })
                    .to_vec();
                tools.push(tool("save_copy", "Private", json!({}), &[]));
                Ok(json!({"ok":true,"result":{"tools":tools}}))
            }))
        });
        assert_eq!(bound["ok"], true);
        let catalog = sessions.catalog();
        let tools = catalog["result"]["tools"].as_array().unwrap();
        assert!(!tools.iter().any(|tool| tool["name"] == "save_copy"));
        for name in names {
            assert!(
                !initial["result"]["tools"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|tool| tool["name"] == name)
            );
            let entry = tools.iter().find(|tool| tool["name"] == name).unwrap();
            let expected = match name {
                "draft_status" | "shared_snapshot" | "list_transactions" | "list_commits" => {
                    json!(["session_id"])
                }
                "undo" | "redo" => {
                    assert_eq!(
                        entry["inputSchema"]["properties"]["transaction_id"],
                        json!({"type":"integer","minimum":0})
                    );
                    json!(["revision", "transaction_id", "session_id"])
                }
                "set_snapshot_tag" => {
                    assert_eq!(
                        entry["inputSchema"]["properties"]["commit"],
                        json!({"type":["string", "null"]})
                    );
                    json!(["name", "commit", "session_id"])
                }
                "submit_draft" => json!(["revision", "title", "session_id"]),
                _ => json!(["revision", "session_id"]),
            };
            assert_eq!(entry["inputSchema"]["required"], expected);
        }
    }

    #[test]
    fn unbind_releases_only_the_callers_socket_and_close_stays_with_the_manager() {
        let mut sessions = Sessions::default();
        let mut other = Sessions::default();
        let connect = |endpoint: Endpoint| -> Result<Socket, String> {
            let (id, project) = match endpoint.port() {
                41 => ("a", PROJECT_A),
                42 => ("b", PROJECT_B),
                _ => panic!("unexpected port"),
            };
            Ok(Box::new(move |request| {
                assert_eq!(request, bind(id));
                Ok(participant(id, project))
            }))
        };
        for id in ["a", "b"] {
            assert_eq!(sessions.route(bind(id), listing, connect)["ok"], true);
        }
        assert_eq!(other.route(bind("a"), listing, connect)["ok"], true);
        let close = json!({"op":"close_session","session_id":"a"});
        let busy = sessions.route(
            close.clone(),
            |request| {
                assert_eq!(request, close);
                error("busy", "The session is still in use.")
            },
            |_| panic!(),
        );
        assert_eq!(busy["code"], "busy");
        for request in [
            json!({"op":"unbind_session"}),
            json!({"op":"unbind_session","session_id":" "}),
            json!({"op":"unbind_session","session_id":"a","actor_id":"other"}),
        ] {
            assert_eq!(local(&mut sessions, request)["code"], "bad_request");
        }
        let unbind = json!({"op":"unbind_session","session_id":"a"});
        assert_eq!(
            local(&mut sessions, unbind.clone()),
            json!({"ok":true,"result":{"session_id":"a","unbound":true}})
        );
        assert_eq!(local(&mut sessions, unbind)["code"], "session_mismatch");
        assert_eq!(
            local(&mut sessions, json!({"op":"get","session_id":"a"}))["code"],
            "session_mismatch"
        );
        assert_eq!(local(&mut sessions, bind("b"))["code"], "conflict");
        assert_eq!(local(&mut other, bind("a"))["code"], "conflict");
        assert_eq!(sessions.route(bind("a"), listing, connect)["ok"], true);
    }

    #[test]
    fn rejects_private_binds_stale_ports_and_wrong_projects() {
        let mut sessions = Sessions::default();
        for request in [
            json!({"op":"bind_session","session_id":"a","actor":" "}),
            json!({"op":"bind_session","session_id":"a","actor":"Reviewer","token":"x"}),
        ] {
            assert_eq!(local(&mut sessions, request)["code"], "bad_request");
        }
        for reply in [participant("b", PROJECT_A), participant("a", PROJECT_B)] {
            let result = sessions.route(bind("a"), listing, |_| {
                Ok(Box::new(move |_| Ok(reply.clone())))
            });
            assert_eq!(result["code"], "session_mismatch");
            assert_eq!(sessions.binding_count(), 0);
        }
        let result = sessions.route(
            bind("a"),
            |request| {
                let mut rows = listing(request);
                rows["result"]["sessions"][0]["build"]["id"] = json!("old");
                rows
            },
            |_| panic!("wrong build"),
        );
        assert_eq!(result["code"], "session_mismatch");
    }

    #[test]
    fn rejects_internal_or_relative_projects_before_connecting_with_a_credential() {
        let mut sessions = Sessions::default();
        let mut resume = bind("a");
        resume["credential"] = json!("b".repeat(64));
        for project in [
            PROJECT_A.replace("A.veltopack", "project.velto"),
            "A.veltopack".into(),
        ] {
            let reply = sessions.route(
                resume.clone(),
                |request| {
                    let mut response = listing(request);
                    response["result"]["sessions"][0]["project"] = json!(project);
                    response
                },
                |_| panic!("unexpected connection"),
            );
            assert_eq!(reply["code"], "session_mismatch");
        }
    }

    #[test]
    fn verifies_the_endpoint_before_disclosing_credentials_and_checks_the_identity() {
        let mut sessions = Sessions::default();
        let mut resume = bind("a");
        for invalid in [
            json!(null),
            json!("A".repeat(64)),
            json!("a".repeat(63)),
            json!("g".repeat(64)),
        ] {
            resume["credential"] = invalid;
            assert_eq!(local(&mut sessions, resume.clone())["code"], "bad_request");
        }
        resume["credential"] = json!("b".repeat(64));
        let invalid = sessions.route(
            resume.clone(),
            |request| {
                let mut rows = listing(request);
                rows["result"]["sessions"][0]["pid"] = json!(0);
                rows
            },
            |_| panic!("invalid engine PID"),
        );
        assert_eq!(invalid["code"], "manager");
        for (id, project) in [("b", PROJECT_A), ("a", PROJECT_B)] {
            let result = sessions.route(resume.clone(), listing, |_| {
                Ok(Box::new(move |request| {
                    assert_eq!(request, json!({"op":"describe"}));
                    Ok(json!({"ok":true,"result":{"session_id":id,"project":project}}))
                }))
            });
            assert_eq!(result["code"], "session_mismatch");
        }
        for (key, value) in [
            ("actor", json!("Someone else")),
            ("actor_id", json!(" ")),
            ("client_id", json!(1)),
            ("role", json!("editor")),
            ("workspace", json!("other")),
            ("capabilities", json!(["edit"])),
            ("credential", json!("bad")),
        ] {
            let mut response = participant("a", PROJECT_A);
            response["result"][key] = value;
            let failure = sessions.route(bind("a"), listing, |_| {
                Ok(Box::new(move |_| Ok(response.clone())))
            });
            assert_eq!(failure["code"], "session_mismatch");
        }
        assert_eq!(sessions.binding_count(), 0);
    }

    #[test]
    fn owner_can_bind_twice_and_edit_without_forwarding_credentials_or_impersonating_a_peer() {
        let mut resume = bind("a");
        resume["credential"] = json!("b".repeat(64));
        for client in ["one", "two"] {
            let mut sessions = Sessions::default();
            let expected = resume.clone();
            let reply = sessions.route(resume.clone(), listing, |_| {
                let mut step = 0;
                Ok(Box::new(move |request| {
                    step += 1;
                    if step == 1 {
                        assert_eq!(request, json!({"op":"describe"}));
                        return Ok(json!({"ok":true,"result":{"session_id":"a","project":PROJECT_A}}));
                    }
                    if step == 2 {
                        assert_eq!(request, expected);
                        return Ok(json!({"ok":true,"result":{"session_id":"a","project":PROJECT_A,
                            "actor":"Reviewer","actor_id":"owner","client_id":client,"role":"owner",
                            "capabilities":["edit","structure","manage"],"tracks":[],"following":false}}));
                    }
                    assert!(request.get("credential").is_none() && request.get("session_id").is_none());
                    match request["op"].as_str().unwrap() {
                        "edit_track" | "edit_clip" | "edit_note" => Ok(json!({"ok":true,"result":{}})),
                        "set_participant" => {
                            assert_eq!(request["capabilities"],json!([]));
                            Ok(json!({"ok":true,"result":{}}))
                        }
                        "follow_selection" => {
                            assert_eq!(request["client_id"],"desktop");
                            Ok(json!({"ok":true,"result":{}}))
                        }
                        "list_participants" => Ok(json!({"ok":true,"result":{"session_id":"a",
                            "participants":[{"actor_id":"other","client_id":client}]}})),
                        _ => panic!("unexpected command"),
                    }
                }))
            });
            assert_eq!(reply["result"]["client_id"], client);
            assert!(reply["result"].get("credential").is_none());
            for request in [
                json!({"op":"edit_track","session_id":"a","revision":1,"action":"add","name":"Lead"}),
                json!({"op":"edit_clip","session_id":"a","revision":2,"action":"add","track":"lead","start":0,"bars":1}),
                json!({"op":"edit_note","session_id":"a","revision":3,"action":"add","track":"lead","clip":"phrase","start":0,"length":1,"midi":60,"velocity":90}),
                json!({"op":"set_participant","session_id":"a","actor_id":"other","role":"editor","capabilities":[]}),
                json!({"op":"follow_selection","session_id":"a","follow":true,"client_id":"desktop"}),
            ] {
                assert_eq!(local(&mut sessions, request)["ok"], true);
            }
            let changed = local(
                &mut sessions,
                json!({"op":"list_participants","session_id":"a"}),
            );
            assert_eq!(changed["code"], "session_mismatch");
            assert_eq!(sessions.binding_count(), 0);
        }
    }

    #[test]
    fn discovery_unions_bound_catalogs_without_changing_the_routing_target() {
        let mut sessions = Sessions::default();
        for id in ["a", "b"] {
            let project = if id == "a" { PROJECT_A } else { PROJECT_B };
            let reply = sessions.route(bind(id), listing, |_| {
                Ok(Box::new(move |request| {
                    if request == bind(id) {
                        return Ok(participant(id, project));
                    }
                    assert_eq!(request, json!({"op":"describe"}));
                    let mut tools = vec![tool("get", "Read", json!({}), &[])];
                    if id == "b" {
                        tools.push(tool("edit_note", "Edit", json!({}), &[]));
                    }
                    Ok(json!({"ok":true,"result":{"tools":tools}}))
                }))
            });
            assert_eq!(reply["ok"], true);
        }
        let catalog = sessions.catalog();
        let tools = catalog["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.iter().filter(|t| t["name"] == "get").count(), 1);
        assert!(tools.iter().any(|t| t["name"] == "edit_note"));
        assert_eq!(
            local(&mut sessions, json!({"op":"edit_note"}))["code"],
            "bad_request"
        );
    }

    #[test]
    fn catalog_adds_session_id_and_preserves_engine_parameters() {
        let mut sessions = Sessions::default();
        let initial = sessions.catalog();
        let initial = initial["result"]["tools"].as_array().unwrap();
        assert_eq!(initial.len(), 5);
        let open = initial
            .iter()
            .find(|t| t["name"] == "open_session")
            .unwrap();
        let fields = &open["inputSchema"]["properties"];
        assert_eq!(fields.as_object().unwrap().len(), 2);
        assert_eq!(fields["desktop"]["type"], "boolean");
        assert!(
            fields["project"]["description"]
                .as_str()
                .unwrap()
                .contains(".veltopack")
        );
        sessions.sockets.insert(
            "a".into(),
            Binding {
                project: PROJECT_A.into(),
                actor_id: "actor-a".into(),
                client_id: "client-a".into(),
                socket: Box::new(|request| {
                    assert_eq!(request, json!({"op":"describe"}));
                    Ok(json!({"ok":true,"result":{"tools":[
                tool("future","Public",json!({"revision":{"type":"integer"}}),&["revision"]),
                tool("manage_session","Private",json!({}),&[]),
                tool("set_participant","Manage",json!({}),&[]),
                tool("bind_session","Hidden token",json!({"token":{}}),&[]),
                tool("unbind_session","Hidden actor",json!({"actor_id":{}}),&[]),
            ],"extensions":[{"name":"script.test"}]}}))
                }),
            },
        );
        let catalog = sessions.catalog();
        let tools = catalog["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 8);
        assert_eq!(tools[7]["name"], "set_participant");
        assert_eq!(tools[5]["name"], "unbind_session");
        let schema = &tools[5]["inputSchema"];
        assert_eq!(schema["required"], json!(["session_id"]));
        assert_eq!(schema["additionalProperties"], false);
        assert_eq!(schema["properties"].as_object().unwrap().len(), 1);
        assert_eq!(schema["properties"]["session_id"]["type"], "string");
        assert_eq!(tools[6]["name"], "future");
        assert_eq!(
            tools[6]["inputSchema"]["properties"]["revision"]["type"],
            "integer"
        );
        assert_eq!(
            tools[6]["inputSchema"]["required"],
            json!(["revision", "session_id"])
        );
        let unbind = json!({"op":"unbind_session","session_id":"a"});
        assert_eq!(local(&mut sessions, unbind)["ok"], true);
        assert_eq!(sessions.binding_count(), 0);
        assert_eq!(sessions.catalog()["result"]["tools"], json!(initial));
    }
}
