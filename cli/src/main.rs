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
    if args.peek().is_some_and(|arg| arg == "--port") {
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
            "usage":"velto [--port N] <op> [JSON|-] | velto [--port N] mcp | velto [--port N] session | velto --build-info",
            "port":port,
            "help":"Run 'velto describe' to list all backend commands. Pass arguments as a JSON object or use - to read UTF-8 JSON from stdin.",
            "examples":["velto get","velto play",r#"velto seek '{"beat":4}'"#]
        }})));
    }
    let raw = args.next();
    if args.next().is_some() || (matches!(op.as_str(), "mcp" | "session") && raw.is_some()) {
        return Err("Too many arguments. Run 'velto --help' for usage.".into());
    }
    if op == "session" {
        // Keep one socket for commands that own live input until EOF.
        use std::io::{BufRead, Write};
        let mut client = Client::connect_as(port, "cli")?;
        let mut out = io::stdout().lock();
        for line in io::stdin().lock().lines() {
            let line = line.map_err(|e| e.to_string())?;
            let request = serde_json::from_str(line.trim_start_matches('\u{feff}'))
                .map_err(|e| format!("Invalid command ({e})"))?;
            writeln!(out, "{}", client.request(request)?)
                .and_then(|_| out.flush())
                .map_err(|e| e.to_string())?;
        }
        return Ok(None);
    }
    if op == "mcp" {
        // stdout belongs exclusively to the MCP transport.
        if let Err(error) = mcp::serve(port) {
            eprintln!("MCP stdio: {error}");
            std::process::exit(1);
        }
        return Ok(None);
    }
    let text = match raw {
        Some(s) if s == "-" => io::read_to_string(io::stdin()).map_err(|e| e.to_string())?,
        Some(s) => s,
        None => "{}".into(),
    };
    let args = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("Invalid JSON arguments ({e})"))?;
    Ok(Some(forward(port, cli_command(&op, args)?, "cli")))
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
