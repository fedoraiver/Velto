//! Line-delimited JSON-RPC over stdio. Tools are described by the running engine.
use serde_json::{Value, json};
use std::io::{self, BufRead, Write};

const LEGACY: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const MODERN: &str = "2026-07-28";

pub fn serve(port: u16) -> io::Result<()> {
    let mut out = io::stdout().lock();
    for line in io::stdin().lock().split(b'\n') {
        let line = line?;
        if let Some(response) = reply(&line, |request| super::forward(port, request)) {
            writeln!(out, "{response}")?;
            out.flush()?;
        }
    }
    Ok(())
}

fn reply(line: &[u8], send: impl FnOnce(Value) -> Value) -> Option<Value> {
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
        && v != MODERN
    {
        return Some(json!({"jsonrpc":"2.0","id":id,"error":{
            "code":-32022,"message":"Unsupported protocol version",
            "data":{"requested":v,"supported":[MODERN]}
        }}));
    }
    let info = json!({"name":"velto","version":env!("CARGO_PKG_VERSION")});
    let mut result = match method {
        "initialize" => {
            let offered = params["protocolVersion"].as_str().unwrap_or_default();
            let chosen = if LEGACY.contains(&offered) {
                offered
            } else {
                LEGACY[0]
            };
            json!({"protocolVersion":chosen,"serverInfo":info,"capabilities":{"tools":{}}})
        }
        "server/discover" => json!({
            "supportedVersions":[MODERN],"capabilities":{"tools":{}},
            "_meta":{"io.modelcontextprotocol/serverInfo":info}
        }),
        "ping" => json!({}),
        "tools/list" => {
            let mut response = send(json!({"op":"describe"}));
            if response["ok"] != true || !response["result"]["tools"].is_array() {
                return fail(
                    -32603,
                    response["error"]
                        .as_str()
                        .unwrap_or("Invalid backend tool catalog"),
                );
            }
            json!({"tools": response["result"]["tools"].take()})
        }
        "tools/call" => {
            let Some(name) = params["name"].as_str() else {
                return fail(-32602, "Missing tool name");
            };
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let command = match super::command(name, args) {
                Ok(command) => command,
                Err(message) => return fail(-32602, message),
            };
            let response = send(command);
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

    #[test]
    fn lists_only_engine_descriptors() {
        let request = br#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;
        let tools = json!([{"name":"future","description":"test","inputSchema":{"type":"object"}}]);
        let response = reply(request, |command| {
            assert_eq!(command, json!({"op":"describe"}));
            json!({"ok":true,"result":{"tools":tools}})
        })
        .unwrap();
        assert_eq!(response["result"], json!({"tools":tools}));
    }

    #[test]
    fn notifications_and_op_overrides_never_reach_backend() {
        assert!(
            reply(
                br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
                |_| panic!()
            )
            .is_none()
        );
        let injection = br#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"x","arguments":{"op":"y"}}}"#;
        assert_eq!(
            reply(injection, |_| panic!()).unwrap()["error"]["code"],
            -32602
        );
    }

    #[test]
    fn routes_future_tools_and_preserves_errors() {
        let request = br#"{"jsonrpc":"2.0","id":"x","method":"tools/call","params":{"name":"future","arguments":{"beat":2}}}"#;
        let envelope = json!({"ok":false,"code":"bad_beat","error":"Out of range"});
        let response = reply(request, |command| {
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
