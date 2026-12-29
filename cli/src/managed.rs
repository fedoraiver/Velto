//! One participant per bound session until unbind, disconnect or stdio exit.
//! The manager only resolves an explicit ID. Never reconnect or replay a command.
use serde_json::{Value, json};
use std::collections::BTreeMap;
use velto_protocol::{Client, build_info, manager};

type Socket = Box<dyn FnMut(Value) -> Result<Value, String>>;

#[derive(Default)]
pub(crate) struct Sessions {
    sockets: BTreeMap<String, Socket>,
}

fn error(code: &str, message: impl AsRef<str>) -> Value {
    json!({"ok":false,"code":code,"error":message.as_ref()})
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
                | "set_participant"
                | "execute_action"
                | "open_project"
                | "new_project"
                | "new_from_template"
                | "save_copy"
                | "collect_project"
                | "pack_project"
                | "recover_backup"
                | "save_template"
                | "save_package"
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
        )
}

impl Sessions {
    pub(crate) fn is_bound(&self) -> bool {
        !self.sockets.is_empty()
    }

    pub(crate) fn request(&mut self, request: Value, source: &'static str) -> Value {
        self.route(request, manage, |port| {
            let mut client = Client::connect_as(port, source)?;
            Ok(Box::new(move |request| client.request(request)))
        })
    }

    fn route(
        &mut self,
        mut request: Value,
        manage: impl FnOnce(Value) -> Value,
        connect: impl FnOnce(u16) -> Result<Socket, String>,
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
        connect: impl FnOnce(u16) -> Result<Socket, String>,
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
        if request.as_object().unwrap().len() != 3 {
            return error(
                "bad_request",
                "bind_session takes only session_id and actor.",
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
        let Some(port) = row["port"]
            .as_u64()
            .and_then(|p| u16::try_from(p).ok())
            .filter(|p| *p != 0)
        else {
            return error("manager", "Invalid session port.");
        };
        let Some(project) = row["project"].as_str().filter(|s| !s.is_empty()) else {
            return error("manager", "Missing session project.");
        };
        let mut socket = match connect(port) {
            Ok(socket) => socket,
            Err(e) => return disconnected(e),
        };
        let reply = match socket(json!({"op":"bind_session","session_id":id,"actor":actor})) {
            Ok(reply) => reply,
            Err(e) => return disconnected(e),
        };
        if reply["ok"] == false {
            return reply;
        }
        let participant = &reply["result"];
        if reply["ok"] != true
            || participant["session_id"] != id
            || participant["project"] != project
            || participant["actor"] != actor
            || participant["role"] != "read"
            || participant["following"] != false
            || !participant["tracks"].as_array().is_some_and(Vec::is_empty)
            || !participant["actor_id"]
                .as_str()
                .is_some_and(|s| !s.trim().is_empty())
        {
            return error(
                "session_mismatch",
                "Unexpected session, project or participant. Check list_sessions and bind_session again.",
            );
        }
        self.sockets.insert(id.to_owned(), socket);
        reply
    }

    fn call(&mut self, id: &str, request: Value) -> Value {
        let Some(socket) = self.sockets.get_mut(id) else {
            return unbound();
        };
        let reply = match socket(request) {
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
        if reply["code"] == "session_mismatch"
            || reply["result"]
                .get("session_id")
                .is_some_and(|actual| actual != id)
        {
            self.sockets.remove(id);
            return error(
                "session_mismatch",
                "Session changed. Check list_sessions and bind_session again before continuing.",
            );
        }
        reply
    }

    // All bound engines have the same build. Only inspect the common public
    // schema here. An explicit tools/call describe still needs its session_id.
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
                "Open or reuse an absolute project path. Only supply media directories the user explicitly authorized.",
                json!({
                    "project":{"type":"string","description":"Absolute project or package path."},
                    "desktop":{"type":"boolean"},
                    "create":{"type":"boolean","default":false},
                    "settings":{"type":"string","description":"Absolute settings path."},
                    "media_dirs":{"type":"array","items":{"type":"string"},"description":"Absolute media directories. Omit for no grants."}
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
                "Join read-only on a persistent connection, then refresh tools/list. Use one client per actor. Pass session_id on every call.",
                json!({
                    "session_id":id, "actor":{"type":"string","minLength":1,"description":"Display name only. The engine assigns actor_id."}
                }),
                &["session_id", "actor"],
            ),
        ];
        if let Some(bound) = self.sockets.keys().next().cloned() {
            tools.push(tool(
                "unbind_session",
                "Release only this client's connection to the specified session. This does not close the session.",
                json!({"session_id":id}),
                &["session_id"],
            ));
            let mut response = self.call(&bound, json!({"op":"describe"}));
            if response["ok"] != true {
                return response;
            }
            let Some(descriptors) = response["result"]["tools"].as_array_mut() else {
                return error("bad_catalog", "Missing engine tool catalog.");
            };
            for mut descriptor in descriptors.drain(..) {
                if !descriptor["name"].as_str().is_some_and(agent_operation) {
                    continue;
                }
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
                if let Some(required) = schema["required"].as_array_mut() {
                    required.push(json!("session_id"));
                    tools.push(descriptor);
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

    fn listing(request: Value) -> Value {
        assert_eq!(request, json!({"op":"list_sessions"}));
        json!({"ok":true,"result":{"sessions":[
            {"session_id":"a","project":"A.velto","port":41,"build":build_info()},
            {"session_id":"b","project":"B.velto","port":42,"build":build_info()}
        ]}})
    }

    fn bind(id: &str) -> Value {
        json!({"op":"bind_session","session_id":id,"actor":"Reviewer"})
    }

    fn participant(id: &str, project: &str) -> Value {
        json!({"ok":true,"result":{"session_id":id,"project":project,"actor":"Reviewer",
            "actor_id":format!("actor-{id}"),"role":"read","tracks":[],"following":false}})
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
        for (id, project, port) in [("a", "A.velto", 41), ("b", "B.velto", 42)] {
            let count = writes.clone();
            let reply = sessions.route(bind(id), listing, |actual| {
                assert_eq!(actual, port);
                let mut first = true;
                Ok(Box::new(move |request: Value| {
                    if first {
                        first = false;
                        assert_eq!(request, bind(id));
                        return Ok(participant(id, project));
                    }
                    assert!(request.get("session_id").is_none());
                    match request["op"].as_str().unwrap() {
                        "list_participants" => Ok(json!({"ok":true,"result":{"session_id":id}})),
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
            json!({"op":"set_participant","session_id":"b"}),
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
    fn unbind_releases_only_the_callers_socket_and_close_stays_with_the_manager() {
        let mut sessions = Sessions::default();
        let mut other = Sessions::default();
        let connect = |port| -> Result<Socket, String> {
            let (id, project) = match port {
                41 => ("a", "A.velto"),
                42 => ("b", "B.velto"),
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
        for reply in [participant("b", "A.velto"), participant("a", "B.velto")] {
            let result = sessions.route(bind("a"), listing, |_| {
                Ok(Box::new(move |_| Ok(reply.clone())))
            });
            assert_eq!(result["code"], "session_mismatch");
            assert!(!sessions.is_bound());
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
    fn catalog_adds_session_id_and_preserves_engine_parameters() {
        let mut sessions = Sessions::default();
        let initial = sessions.catalog();
        let initial = initial["result"]["tools"].as_array().unwrap();
        assert_eq!(initial.len(), 5);
        assert!(initial.iter().any(|t| t["name"] == "open_session"
            && t["inputSchema"]["properties"]["media_dirs"]["type"] == "array"));
        sessions.sockets.insert(
            "a".into(),
            Box::new(|request| {
                assert_eq!(request, json!({"op":"describe"}));
                Ok(json!({"ok":true,"result":{"tools":[
                tool("future","Public",json!({"revision":{"type":"integer"}}),&["revision"]),
                tool("manage_session","Private",json!({}),&[]),
                tool("set_participant","Desktop",json!({}),&[]),
                tool("bind_session","Hidden token",json!({"token":{}}),&[]),
                tool("unbind_session","Hidden actor",json!({"actor_id":{}}),&[]),
            ],"extensions":[{"name":"script.test"}]}}))
            }),
        );
        let catalog = sessions.catalog();
        let tools = catalog["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 7);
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
        assert!(!sessions.is_bound());
        assert_eq!(sessions.catalog()["result"]["tools"], json!(initial));
    }
}
