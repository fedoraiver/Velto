mod api;
mod audio;
mod edit;
mod format;
mod i18n;
mod reload;
mod session;
mod settings;

use model::{DEFAULT_PORT, ENDPOINT};
use serde_json::json;
use std::{
    env,
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::PathBuf,
    process::ExitCode,
    sync::{Arc, mpsc},
    thread,
    time::Duration,
};
use tungstenite::{
    Message, accept_hdr_with_config,
    handshake::server::{Request, Response},
    http::StatusCode,
    protocol::WebSocketConfig,
};
use velto_protocol as model;

struct Call {
    request: api::Command,
    lang: Option<i18n::Lang>,
    response: mpsc::Sender<String>,
}

fn decode(text: &str) -> serde_json::Result<(api::Command, Option<i18n::Lang>)> {
    let mut wire: serde_json::Value = serde_json::from_str(text)?;
    let lang = wire
        .as_object_mut()
        .and_then(|o| o.remove("lang"))
        .map(serde_json::from_value)
        .transpose()?;
    Ok((serde_json::from_value(wire)?, lang))
}

fn client(stream: TcpStream, tx: &mpsc::SyncSender<Call>) {
    let timeout = Some(Duration::from_secs(30));
    let _ = stream.set_read_timeout(timeout);
    let _ = stream.set_write_timeout(timeout);
    let _ = stream.set_nodelay(true);
    let check = |req: &Request, response: Response| {
        if req.uri().path() != ENDPOINT || req.headers().contains_key("origin") {
            let mut deny =
                tungstenite::http::Response::new(Some("Local native clients only".into()));
            *deny.status_mut() = StatusCode::FORBIDDEN;
            return Err(deny);
        }
        Ok(response)
    };
    let mut config = WebSocketConfig::default();
    config.max_frame_size = config.max_message_size;
    let Ok(mut ws) = accept_hdr_with_config(stream, check, Some(config)) else {
        return;
    };
    while let Ok(message) = ws.read() {
        let body = match message {
            Message::Text(text) => match decode(&text) {
                Ok((request, lang)) => {
                    let (response, result) = mpsc::channel();
                    if tx
                        .send(Call {
                            request,
                            lang,
                            response,
                        })
                        .is_err()
                    {
                        break;
                    }
                    let Ok(body) = result.recv() else { break };
                    body
                }
                Err(e) => {
                    json!({"ok":false,"code":"bad_request","error":e.to_string()}).to_string()
                }
            },
            Message::Close(_) => break,
            Message::Binary(_) => {
                json!({"ok":false,"code":"bad_request","error":"Expected JSON text"}).to_string()
            }
            _ => continue,
        };
        if ws.send(Message::text(body)).is_err() {
            break;
        }
    }
}

fn run() -> Result<(), String> {
    let mut args = env::args().skip(1);
    let mut port = DEFAULT_PORT;
    let mut file = None;
    let mut config = settings::default_path();
    const USAGE: &str =
        "velto-engine <project.velto> [--port 47351] [--settings path/to/settings.json]";
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(());
            }
            "--port" => {
                port = args
                    .next()
                    .and_then(|s| s.parse().ok())
                    .filter(|n| *n > 0)
                    .ok_or(USAGE)?
            }
            "--settings" => config = PathBuf::from(args.next().ok_or(USAGE)?),
            _ if file.is_none() && !arg.starts_with('-') => file = Some(PathBuf::from(arg)),
            _ => return Err(USAGE.into()),
        }
    }
    if !config
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("json"))
    {
        return Err("Expected a .json settings file".into());
    }
    let path = file
        .ok_or(USAGE)?
        .canonicalize()
        .map_err(|e| format!("Unable to open project · {e}"))?;
    if !path.is_file()
        || !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("velto"))
    {
        return Err("Expected a .velto project file".into());
    }
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
        .map_err(|e| format!("Unable to bind port {port} · {e}"))?;
    eprintln!(
        "Velto  ·  ws://127.0.0.1:{port}{ENDPOINT}  ·  {}",
        path.display()
    );
    let mut session = session::Session::open(path, config);
    let (tx, rx) = mpsc::sync_channel::<Call>(32);
    thread::spawn(move || {
        let tx = Arc::new(tx);
        for stream in listener.incoming().flatten() {
            if Arc::strong_count(&tx) > 32 {
                continue;
            }
            let tx = tx.clone();
            thread::spawn(move || client(stream, &tx));
        }
    });

    // One owner serializes every read and mutation. Audio consumes prepared plans independently.
    loop {
        session.poll();
        match rx.recv_timeout(Duration::from_millis(25)) {
            Ok(call) => {
                let _ = call
                    .response
                    .send(session.dispatch(call.request, call.lang));
            }
            Err(mpsc::RecvTimeoutError::Timeout) => (),
            Err(_) => return Err("Connection service stopped".into()),
        }
    }
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
