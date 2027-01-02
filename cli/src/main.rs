mod managed;
mod mcp;

use serde_json::{Value, json};
use std::{env, io, process::ExitCode};
use velto_protocol::{Client, DEFAULT_PORT, command};

fn main() -> ExitCode {
    let response = match run() {
        Ok(Some(response)) => response,
        Ok(None) => return ExitCode::SUCCESS,
        Err(message) => json!({"ok":false, "code":"cli", "error":message}),
    };
    println!("{response}");
    if response["ok"] == true {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn run() -> Result<Option<Value>, String> {
    let mut args = env::args().skip(1).peekable();
    let mut port = DEFAULT_PORT;
    let explicit_port = args.peek().is_some_and(|arg| arg == "--port");
    if explicit_port {
        args.next();
        port = args
            .next()
            .and_then(|p| p.parse::<u16>().ok())
            .filter(|p| *p != 0)
            .ok_or("--port must be an integer from 1 to 65535")?;
    }
    let op = args.next().unwrap_or_default();
    if op == "--build-info" && args.len() == 0 {
        println!("{}", velto_protocol::build_info());
        return Ok(None);
    }
    if matches!(op.as_str(), "" | "-h" | "--help") {
        return Ok(Some(json!({"ok":true, "result":{
            "usage":"velto-cli [--port N] <op> [JSON|-] | velto-cli [--port N] mcp | velto-cli [--port N] session | velto-cli manage <op> [JSON|-] | velto-cli mcp --manager [--allow-create-in <absolute-directory>]... | velto-cli session --manager | velto-cli --build-info",
            "port":port,
            "help":"Run 'velto-cli describe' to list all backend commands. Pass arguments as a JSON object or use - to read UTF-8 JSON from stdin.",
            "examples":["velto-cli get","velto-cli play",r#"velto-cli seek '{"beat":4}'"#,"velto-cli manage list_sessions"],
            "manage":"Use list_sessions, open_session, show_session or close_session. Pass an absolute .veltopack path in project and a desktop boolean. Set create:true to create a new package without overwriting. Only local CLI management accepts an absolute settings path and explicit external media_dirs. Generated package media needs no directory grant.",
            "claim_owner":"To claim a new headless package, pass create:true, desktop:false and claim_owner:true to open_session. Keep the returned credential private. MCP creation requires a local --allow-create-in grant.",
            "session --manager":"Send one JSON command per line until EOF. Bind each session with actor and optionally credential. Without a credential you get a new viewer identity and private credential. Include session_id on every command. Use another process for a second client of the same session. After disconnect, bind again with your credential and check state before retrying.",
            "workspace":"Choose shared or independent on bind_session. Owners and Editors with direct editing access default to shared. Other participants work independently. Check draft_status for workspace, behind and can_save. Editors need an explicit save grant. Contributors submit drafts for review.",
            "history":"Managed undo and redo require the current revision and transaction_id from status.undo_id or status.redo_id. Shared history can include other actors' edits. Use list_transactions and list_commits to inspect history.",
            "lines":[{"op":"bind_session","session_id":"ID","actor":"Reviewer","workspace":"independent"},{"op":"draft_status","session_id":"ID"},{"op":"list_participants","session_id":"ID"},{"op":"follow_selection","session_id":"ID","follow":true}]
        }})));
    }
    if op == "manage" {
        if explicit_port {
            return Err("The manager chooses the port. Omit --port.".into());
        }
        let name = args.next().ok_or("Expected a management operation.")?;
        return Ok(Some(managed::manage(command(&name, arguments(args)?)?)));
    }
    if !matches!(op.as_str(), "mcp" | "session") {
        return Ok(Some(forward(
            port,
            cli_command(&op, arguments(args)?)?,
            "cli",
        )));
    }
    let managed = args.next_if(|arg| arg == "--manager").is_some();
    if managed && explicit_port {
        return Err("The manager chooses the port. Omit --port.".into());
    }
    let mut roots = managed::CreationRoots::default();
    if managed && op == "mcp" {
        while args.next_if(|arg| arg == "--allow-create-in").is_some() {
            roots.add(args.next().ok_or("Missing --allow-create-in directory.")?)?;
        }
    }
    if args.next().is_some() {
        return Err("Too many arguments. Run 'velto-cli --help' for usage.".into());
    }
    if op == "session" {
        // Keep one socket for commands that own live input until EOF.
        use std::io::{BufRead, Write};
        let mut client = if managed {
            None
        } else {
            Some(Client::connect_as(port, "cli")?)
        };
        let mut sessions = managed::Sessions::default();
        let mut out = io::stdout().lock();
        for line in io::stdin().lock().lines() {
            let line = line.map_err(|e| e.to_string())?;
            let request = serde_json::from_str(line.trim_start_matches('\u{feff}'))
                .map_err(|e| format!("Invalid command ({e})"))?;
            let reply = match &mut client {
                Some(client) => client.request(request)?,
                None => sessions.request(request, "cli"),
            };
            writeln!(out, "{reply}")
                .and_then(|_| out.flush())
                .map_err(|e| e.to_string())?;
        }
        return Ok(None);
    }
    // stdout belongs exclusively to the MCP transport.
    if let Err(error) = mcp::serve((!managed).then_some(port), roots) {
        eprintln!("MCP stdio: {error}");
        std::process::exit(1);
    }
    Ok(None)
}

fn arguments(mut args: impl Iterator<Item = String>) -> Result<Value, String> {
    let raw = args.next();
    if args.next().is_some() {
        return Err("Too many arguments. Run 'velto-cli --help' for usage.".into());
    }
    let text = match raw {
        Some(s) if s == "-" => io::read_to_string(io::stdin()).map_err(|e| e.to_string())?,
        Some(s) => s,
        None => "{}".into(),
    };
    serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("Invalid JSON arguments ({e})"))
}

fn cli_command(op: &str, args: Value) -> Result<Value, &'static str> {
    let mut request = command(op, args)?;
    if op.starts_with("midi.") {
        request.as_object_mut().unwrap().remove("op");
        return Ok(json!({"op":"execute_action","id":op,"arguments":request,"origin":"cli"}));
    }
    Ok(request)
}

fn forward(port: u16, request: Value, source: &'static str) -> Value {
    Client::connect_as(port, source)
        .and_then(|mut client| client.request(request))
        .unwrap_or_else(|error| json!({"ok":false,"code":"transport","error":error}))
}

#[test]
fn audio_unit_requests_preserve_identity_and_scan_scope_without_connecting() {
    for format in ["auv2", "auv3"] {
        let cid = "61756d756162636441424344";
        let pin = "ab".repeat(32);
        for (op, args) in [
            (
                "edit_plugin_device",
                json!({"revision":1,"action":"add","track":"keys","format":format,"class_id":cid,"fingerprint":pin}),
            ),
            ("scan_plugin", json!({"id":"module","fingerprint":pin})),
            ("discover_plugins", json!({})),
            (
                "sample_curve",
                json!({"address":format!("plugin:keys:{format}_42"),"beat":0}),
            ),
        ] {
            let parsed = arguments([args.to_string()].into_iter()).unwrap();
            let mut expected = args;
            expected["op"] = json!(op);
            assert_eq!(cli_command(op, parsed).unwrap(), expected);
        }
    }
}
