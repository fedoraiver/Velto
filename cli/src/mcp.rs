//! Line-delimited JSON-RPC over stdio. Tools are described by the running engine.
use super::managed::{CreationRoots, Sessions};
use serde_json::{Value, json};
use std::io::{self, BufRead, Write};
use velto_protocol::Client;

const INITIALIZE_VERSION: &str = "2025-11-25";
const DISCOVERY_VERSION: &str = "2026-07-28";

enum ToolRequest {
    List,
    Call(Value),
}

impl ToolRequest {
    fn command(self) -> Value {
        match self {
            Self::List => json!({"op":"describe"}),
            Self::Call(command) => command,
        }
    }
}

pub fn serve(port: Option<u16>, roots: CreationRoots) -> io::Result<()> {
    let mut out = io::stdout().lock();
    let mut live = None;
    let mut sessions = Sessions::for_mcp(roots);
    let mut initialized = false;
    for line in io::stdin().lock().split(b'\n') {
        let line = line?;
        let bound = sessions.binding_count();
        let response = reply(&line, port.is_none(), |request| match (port, request) {
            (Some(port), request) => forward(port, &mut live, request.command()),
            (None, ToolRequest::List) => sessions.catalog(),
            (None, ToolRequest::Call(command)) => sessions.request(command, "mcp"),
        });
        if let Some(response) = response {
            writeln!(out, "{response}")?;
            initialized |= response["result"]["capabilities"]["tools"]["listChanged"] == true;
            if initialized && bound != sessions.binding_count() {
                writeln!(
                    out,
                    "{}",
                    json!({"jsonrpc":"2.0","method":"notifications/tools/list_changed"})
                )?;
            }
            out.flush()?;
        }
    }
    Ok(())
}

fn uses_live_connection(request: &Value) -> bool {
    matches!(
        request["op"].as_str(),
        Some("midi_input" | "midi_recording" | "set_audio_input" | "audio_recording")
    ) || (request["op"] == "execute_action"
        && request["id"].as_str().is_some_and(|id| {
            id.starts_with("midi.")
                || matches!(id, "velto.audio_recording" | "velto.set_audio_input")
        }))
}

fn forward(port: u16, live: &mut Option<Client>, request: Value) -> Value {
    if live.is_none() && !uses_live_connection(&request) {
        return super::forward(port, request, "mcp");
    }
    // The engine owns live input by socket. Never replay a request with an
    // uncertain outcome after a disconnect.
    let result = match live {
        Some(client) => client.request(request),
        None => {
            Client::connect_as(port, "mcp").and_then(|client| live.insert(client).request(request))
        }
    };
    result.unwrap_or_else(|error| {
        *live = None;
        json!({"ok":false,"code":"transport","error":error})
    })
}

fn reply(line: &[u8], managed: bool, send: impl FnOnce(ToolRequest) -> Value) -> Option<Value> {
    let line = line.strip_prefix(b"\xef\xbb\xbf").unwrap_or(line);
    let Ok(request) = serde_json::from_slice::<Value>(line) else {
        return Some(
            json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}}),
        );
    };
    let id = &request["id"];
    let method = request["method"].as_str().unwrap_or_default();
    if request["jsonrpc"] != "2.0"
        || method.is_empty()
        || (request.get("id").is_some() && !(id.is_i64() || id.is_u64() || id.is_string()))
    {
        return Some(
            json!({"jsonrpc":"2.0","id":null,"error":{"code":-32600,"message":"Invalid request"}}),
        );
    }
    // Never execute tools from notifications, including malformed calls without an id.
    request.get("id")?;
    let fail = |code: i32, message: &str| {
        Some(json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}}))
    };
    let params = &request["params"];
    if request.get("params").is_some() && !params.is_object() {
        return fail(-32602, "Expected an object for params");
    }
    let version = params["_meta"].get("io.modelcontextprotocol/protocolVersion");
    if let Some(v) = version
        && v != DISCOVERY_VERSION
    {
        return Some(json!({"jsonrpc":"2.0","id":id,"error":{
            "code":-32022,"message":"Unsupported protocol version",
            "data":{"requested":v,"supported":[DISCOVERY_VERSION]}
        }}));
    }
    let info = json!({"name":"velto","version":env!("CARGO_PKG_VERSION")});
    let tools = if managed {
        json!({"listChanged":true})
    } else {
        json!({})
    };
    let mut result = match method {
        "initialize" => json!({
            "protocolVersion":INITIALIZE_VERSION,"serverInfo":info,"capabilities":{"tools":tools}
        }),
        "server/discover" => json!({
            "supportedVersions":[DISCOVERY_VERSION],"capabilities":{"tools":tools},
            "_meta":{"io.modelcontextprotocol/serverInfo":info}
        }),
        "ping" => json!({}),
        "tools/list" => {
            let mut response = send(ToolRequest::List);
            if response["ok"] != true || !response["result"]["tools"].is_array() {
                return fail(
                    -32603,
                    response["error"]
                        .as_str()
                        .unwrap_or("Invalid backend tool catalog"),
                );
            }
            let mut tools = response["result"]["tools"].take();
            if let Some(ext) = response["result"]["extensions"].as_array() {
                tools.as_array_mut().unwrap().extend(ext.iter().cloned());
            }
            json!({"tools": tools})
        }
        "tools/call" => {
            let Some(name) = params["name"].as_str() else {
                return fail(-32602, "Missing tool name");
            };
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let mut command = match super::command(name, args) {
                Ok(command) => command,
                Err(message) => return fail(-32602, message),
            };
            if name.contains('.') && !managed {
                command.as_object_mut().unwrap().remove("op");
                command =
                    json!({"op":"execute_action","id":name,"arguments":command,"origin":"mcp"});
            } else if matches!(
                name,
                "list_actions"
                    | "describe_action"
                    | "execute_action"
                    | "get_actions_status"
                    | "cancel_action"
            ) {
                command["origin"] = json!("mcp");
                if name == "execute_action" && command.get("ui").is_some() {
                    return fail(-32602, "A UI snapshot is local to the desktop.");
                }
            } else if name == "sync" && command.get("view").is_some() {
                return fail(-32602, "Only the desktop can publish a view.");
            }
            let response = send(ToolRequest::Call(command));
            json!({"content":[{"type":"text","text":response.to_string()}],"isError":response["ok"] != true})
        }
        _ => return fail(-32601, "Method not found"),
    };
    if version.is_some() || method == "server/discover" {
        result["resultType"] = "complete".into();
    }
    Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn direct_reply(line: &[u8], send: impl FnOnce(Value) -> Value) -> Option<Value> {
        reply(line, false, |request| send(request.command()))
    }

    #[test]
    fn handshake_versions_do_not_downgrade_to_the_offer() {
        let request = br#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05"}}"#;
        let init = direct_reply(request, |_| panic!()).unwrap();
        assert_eq!(init["result"]["protocolVersion"], INITIALIZE_VERSION);

        let discover = br#"{"jsonrpc":"2.0","id":2,"method":"server/discover"}"#;
        let result = direct_reply(discover, |_| panic!()).unwrap();
        assert_eq!(
            result["result"]["supportedVersions"],
            json!([DISCOVERY_VERSION])
        );
        let call = br#"{"jsonrpc":"2.0","id":3,"method":"tools/list","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2025-03-26"}}}"#;
        let denied = direct_reply(call, |_| panic!()).unwrap();
        assert_eq!(denied["error"]["code"], -32022);
    }

    #[test]
    fn managed_discovery_is_distinct_from_an_explicit_describe_call() {
        let initialize = br#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#;
        let initialized = reply(initialize, true, |_| panic!()).unwrap();
        assert_eq!(
            initialized["result"]["capabilities"]["tools"]["listChanged"],
            true
        );
        let list = br#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#;
        let mut sessions = Sessions::default();
        let catalog = reply(list, true, |request| {
            assert!(matches!(request, ToolRequest::List));
            sessions.catalog()
        })
        .unwrap();
        assert_eq!(catalog["result"]["tools"][4]["name"], "bind_session");
        let schema = &catalog["result"]["tools"][4]["inputSchema"];
        assert_eq!(schema["required"], json!(["session_id", "actor"]));
        assert_eq!(
            schema["properties"]["workspace"]["enum"],
            json!(["shared", "independent"])
        );
        assert!(schema["properties"]["workspace"].get("default").is_none());
        let describe =
            br#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"describe"}}"#;
        let failure = reply(describe, true, |request| {
            let ToolRequest::Call(command) = request else {
                panic!()
            };
            sessions.request(command, "mcp")
        })
        .unwrap();
        assert_eq!(failure["result"]["isError"], true);
        assert!(
            failure["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("session_id")
        );
        let notification = br#"{"jsonrpc":"2.0","method":"tools/call","params":{"name":"close_session","arguments":{"session_id":"a"}}}"#;
        assert!(reply(notification, true, |_| panic!()).is_none());
    }

    #[test]
    fn managed_creation_cannot_be_enabled_by_a_tool_call() {
        let mut sessions = Sessions::default();
        let call = json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
            "params":{"name":"open_session","arguments":{"project":"new.veltopack","desktop":false,
                "create":true,"claim_owner":true,"allow_create_in":["."]}}});
        let response = reply(call.to_string().as_bytes(), true, |request| {
            sessions.request(request.command(), "mcp")
        })
        .unwrap();
        let result = &response["result"];
        assert_eq!(result["isError"], true);
        let envelope: Value =
            serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(envelope["code"], "forbidden");
        let catalog = sessions.catalog();
        let tools = &catalog["result"]["tools"];
        assert!(
            tools[1]["inputSchema"]["properties"]
                .get("claim_owner")
                .is_none()
        );
        assert_eq!(
            tools[4]["inputSchema"]["properties"]["credential"]["writeOnly"],
            true
        );
    }

    #[test]
    fn managed_unbind_requires_a_call_id_and_reports_a_missing_binding() {
        let mut request = json!({"jsonrpc":"2.0","method":"tools/call",
            "params":{"name":"unbind_session","arguments":{"session_id":"a"}}});
        assert!(reply(request.to_string().as_bytes(), true, |_| panic!()).is_none());

        request["id"] = json!(1);
        let mut sessions = Sessions::default();
        let response = reply(request.to_string().as_bytes(), true, |request| {
            let ToolRequest::Call(command) = request else {
                panic!()
            };
            assert_eq!(command, json!({"op":"unbind_session","session_id":"a"}));
            sessions.request(command, "mcp")
        })
        .unwrap();
        assert_eq!(response["result"]["isError"], true);
        let text = response["result"]["content"][0]["text"].as_str().unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(text).unwrap()["code"],
            "session_mismatch"
        );
    }

    #[test]
    fn stop_sounds_preserves_cli_scope_and_needs_no_live_input_socket() {
        for arguments in [json!({}), json!({"track":"keys"})] {
            let cli = crate::cli_command("stop_sounds", arguments.clone()).unwrap();
            let mut expected = arguments.clone();
            expected["op"] = json!("stop_sounds");
            assert_eq!(cli, expected);
            for name in ["stop_sounds", "velto.stop_sounds"] {
                let call = json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
                    "params":{"name":name,"arguments":arguments}});
                let response = direct_reply(call.to_string().as_bytes(), |request| {
                    if name == "stop_sounds" {
                        assert_eq!(request, cli);
                    } else {
                        assert_eq!(
                            request,
                            json!({"op":"execute_action","id":name,
                            "origin":"mcp","arguments":arguments})
                        );
                    }
                    assert!(!uses_live_connection(&request));
                    json!({"ok":true})
                })
                .unwrap();
                assert_eq!(response["result"]["isError"], false);
            }
        }
    }

    #[test]
    fn recording_tools_use_the_live_input_connection() {
        for name in [
            "midi_recording",
            "midi.recording",
            "midi_input",
            "midi.note_off",
            "audio_recording",
            "set_audio_input",
            "velto.audio_recording",
            "velto.set_audio_input",
            "status",
        ] {
            let call = json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
                "params":{"name":name,"arguments":{}}});
            let response = direct_reply(call.to_string().as_bytes(), |request| {
                assert_eq!(uses_live_connection(&request), name != "status");
                json!({"ok":true})
            })
            .unwrap();
            assert_eq!(response["result"]["isError"], false);
        }
    }

    #[test]
    fn lists_only_engine_descriptors() {
        let request = br#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;
        let tools = json!([{"name":"future","description":"test","inputSchema":{"type":"object"}}]);
        let response = direct_reply(request, |command| {
            assert_eq!(command, json!({"op":"describe"}));
            json!({"ok":true,"result":{"tools":tools}})
        })
        .unwrap();
        assert_eq!(response["result"], json!({"tools":tools}));
    }

    #[test]
    fn notifications_and_op_overrides_never_reach_backend() {
        assert!(
            direct_reply(
                br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
                |_| panic!()
            )
            .is_none()
        );
        let injection = br#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"x","arguments":{"op":"y"}}}"#;
        assert_eq!(
            direct_reply(injection, |_| panic!()).unwrap()["error"]["code"],
            -32602
        );
    }

    #[test]
    fn routes_future_tools_and_preserves_errors() {
        let request = br#"{"jsonrpc":"2.0","id":"x","method":"tools/call","params":{"name":"future","arguments":{"beat":2}}}"#;
        let envelope = json!({"ok":false,"code":"bad_beat","error":"Out of range"});
        let response = direct_reply(request, |command| {
            assert_eq!(command, json!({"op":"future","beat":2}));
            envelope.clone()
        })
        .unwrap();
        assert_eq!(response["id"], "x");
        assert_eq!(response["result"]["isError"], true);
        assert_eq!(
            response["result"]["content"][0]["text"],
            envelope.to_string()
        );
    }
}
