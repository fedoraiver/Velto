mod admission;
mod api;
mod ara_archive;
mod audio;
mod background;
#[cfg(all(windows, target_arch = "x86_64"))]
mod desktop;
#[cfg(all(windows, target_arch = "x86_64"))]
mod desktop_focus;
mod edit;
mod format;
mod i18n;
mod identity;
mod media;
mod package;
mod package_workspace;
mod plugin_state;
mod plugins;
use velto_local::project_lock;
mod reload;
mod resource_pool;
mod scripts;
mod session;
mod settings;
#[cfg(all(not(test), windows, target_arch = "x86_64"))]
use velto_local::user_data;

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

enum Call {
    Request {
        connection: u64,
        challenge: Option<u128>,
        source: &'static str,
        request: Box<api::Command>,
        socket: std::sync::Weak<()>,
        response: mpsc::Sender<String>,
    },
    Disconnect(u64),
    #[cfg(all(windows, target_arch = "x86_64"))]
    Reopen(desktop::Request),
}

impl Call {
    fn handle(self, session: &mut session::Session) {
        match self {
            Call::Request {
                connection,
                challenge,
                source,
                request,
                socket,
                response,
            } => {
                session.export_socket = socket;
                let body = session.dispatch_socket(connection, *request, source, challenge);
                session.export_socket = Default::default();
                let _ = response.send(body);
            }
            Call::Disconnect(connection) => session.disconnect(connection),
            #[cfg(all(windows, target_arch = "x86_64"))]
            Call::Reopen(request) => request.handle(session),
        }
    }
}

struct Connection<'a> {
    id: u64,
    tx: &'a mpsc::SyncSender<Call>,
}

impl Drop for Connection<'_> {
    fn drop(&mut self) {
        // Cleanup must follow all requests on this socket, even on write
        // failure. Only the network thread may wait for control queue space.
        let _ = self.tx.send(Call::Disconnect(self.id));
    }
}

fn accepted_long_request(body: &str, binding: bool, realtime: bool, retry: bool) -> bool {
    (binding || realtime || retry)
        && serde_json::from_str::<serde_json::Value>(body).is_ok_and(|v| {
            v["ok"] == true && (binding || realtime || v["result"]["job"]["realtime"] == true)
        })
}

#[test]
fn realtime_export_keeps_only_accepted_requests_live() {
    let failed = r#"{"ok":false,"code":"denied"}"#;
    let queued = r#"{"ok":true,"result":{"jobs":[1]}}"#;
    let retry = r#"{"ok":true,"result":{"job":{"realtime":true}}}"#;
    assert!(!accepted_long_request(failed, false, true, false));
    assert!(!accepted_long_request(failed, false, false, true));
    assert!(!accepted_long_request(queued, false, false, false));
    assert!(!accepted_long_request(queued, false, false, true));
    assert!(accepted_long_request(queued, false, true, false));
    assert!(accepted_long_request(retry, false, false, true));
    assert!(accepted_long_request(queued, true, false, false));
    assert!(!accepted_long_request(failed, true, false, false));
}

fn client(
    stream: TcpStream,
    tx: &mpsc::SyncSender<Call>,
    id: u64,
    admission: &admission::Admission,
) {
    let timeout = Some(Duration::from_secs(30));
    let _ = stream.set_read_timeout(timeout);
    let _ = stream.set_write_timeout(timeout);
    let _ = stream.set_nodelay(true);
    let mut source = "client";
    let mut challenge = None;
    let check = |req: &Request, mut response: Response| {
        if req.uri().path() != ENDPOINT || req.headers().contains_key("origin") {
            let mut deny =
                tungstenite::http::Response::new(Some("Local native clients only".into()));
            *deny.status_mut() = StatusCode::FORBIDDEN;
            return Err(deny);
        }
        source = match req
            .headers()
            .get("velto-client")
            .and_then(|s| s.to_str().ok())
        {
            Some("cli") => "cli",
            Some("mcp") => "mcp",
            Some("desktop") => {
                // Never accept a challenge supplied by the peer. A label, a
                // sync view and knowledge of this nonce confer no permissions.
                let nonce = rand::random::<u128>();
                response.headers_mut().insert(
                    model::keyboard::editor::DESKTOP_CHALLENGE,
                    format!("{nonce:032x}").parse().unwrap(),
                );
                challenge = Some(nonce);
                "client"
            }
            _ => "client",
        };
        Ok(response)
    };
    let mut config = WebSocketConfig::default();
    config.max_frame_size = config.max_message_size;
    let Ok(mut ws) = accept_hdr_with_config(stream, check, Some(config)) else {
        return;
    };
    let _connection = Connection { id, tx };
    // Drop the socket's sole strong reference before Connection::drop can
    // block on the disconnect queue. No pending request prolongs its life.
    let socket = Arc::new(());
    let mut live = false;
    while let Ok(message) = ws.read() {
        let Some(_request) = admission.request() else {
            break;
        };
        let body = match message {
            Message::Text(text) => match serde_json::from_str(&text) {
                Ok(request) => {
                    // A held key or a long rest needs no sync traffic. The
                    // loopback socket still reports close and process exit.
                    if !live
                        && (matches!(
                            &request,
                            api::Command::MidiInput(_)
                                | api::Command::MidiRecording(_)
                                | api::Command::AudioRecording(_)
                                | api::Command::SetAudioInput { .. }
                        ) || matches!(&request, api::Command::ExecuteAction { id, .. } if id.starts_with("midi.") || matches!(id.as_str(), "velto.audio_recording" | "velto.set_audio_input")))
                    {
                        live = ws.get_mut().set_read_timeout(None).is_ok();
                    }
                    let binding = matches!(request, api::Command::BindSession { .. });
                    let realtime = matches!(&request, api::Command::QueueExports(b) if b.realtime);
                    let retry = matches!(request, api::Command::RetryExport { .. });
                    let (response, result) = mpsc::channel();
                    if source == "client"
                        && matches!(request, api::Command::Sync { view: Some(_), .. })
                    {
                        source = "gui";
                    }
                    if tx
                        .send(Call::Request {
                            connection: id,
                            socket: Arc::downgrade(&socket),
                            challenge,
                            request: Box::new(request),
                            source,
                            response,
                        })
                        .is_err()
                    {
                        break;
                    }
                    let Ok(body) = result.recv() else { break };
                    if (binding || !live) && accepted_long_request(&body, binding, realtime, retry)
                    {
                        live = ws.get_mut().set_read_timeout(None).is_ok();
                    }
                    body
                }
                Err(e) => {
                    json!({"ok":false,"code":"bad_request","error":e.to_string()}).to_string()
                }
            },
            Message::Close(_) => {
                drop(socket);
                let _ = ws.flush();
                break;
            }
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
    // Consume the manager capability before creating threads or other processes.
    let token = env::var("VELTO_MANAGER_TOKEN").ok();
    if token.is_some() {
        // SAFETY: run is called once by main, before any worker or library initialization.
        unsafe { env::remove_var("VELTO_MANAGER_TOKEN") };
    }
    let mut managed = None;
    let mut create = false;
    let mut claim_owner = false;
    let mut args = env::args().skip(1);
    if env::args_os().skip(1).eq(["--build-info"]) {
        println!("{}", model::build_info());
        return Ok(());
    }
    #[cfg(any(
        all(windows, target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64")
    ))]
    if args.len() == 1
        && env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--plugin-host"))
    {
        return plugins::host::child();
    }
    #[cfg(any(
        all(windows, target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64")
    ))]
    if args.len() == 1
        && env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--plugin-probe"))
    {
        return plugins::probe_child();
    }
    let mut port = DEFAULT_PORT;
    let mut file = None;
    let mut config = settings::default_path();
    let mut actions = None;
    let mut rust_approval: Option<String> = None;
    let mut desktop = false;
    #[cfg(all(windows, target_arch = "x86_64"))]
    let mut reopen = None;
    let mut allow_audio_input = false;
    let mut allow_audio_recording = false;
    let mut plugin_dirs = Vec::new();
    let mut media_dirs = Vec::new();
    let mut adapter_fixtures = Vec::new();
    let mut adapter_plans = Vec::new();
    let mut host_adapters = Vec::new();
    let mut midi_ports = vec![];
    const USAGE: &str = "velto-engine <project.veltopack> [--desktop] [--port 47351] [--settings path/to/settings.json] [--actions trusted.json [--approve-rust-extensions manifest_sha256]] [--allow-audio-input | --allow-audio-recording] [--allow-midi ID]... [--media-dir directory]... [--vst3-dir directory]... [--clap-dir directory]... [--vst2-dir directory]... [--adapter-host store match.json sha256]... [--adapter-access store match.json sha256]... [--adapter-fixture store match.json]... [--adapter-runtime store plan.json sha256 [--adapter-editor instance]]...\nvelto-engine --list-midi-ports\nvelto-engine --build-info";
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(());
            }
            "--managed" if managed.is_none() => managed = Some(args.next().ok_or(USAGE)?),
            "--create" => create = true,
            "--claim-owner" if !claim_owner => claim_owner = true,
            "--port" => port = args.next().and_then(|s| s.parse().ok()).ok_or(USAGE)?,
            "--actions" => actions = Some(PathBuf::from(args.next().ok_or(USAGE)?)),
            "--approve-rust-extensions" if rust_approval.is_none() => {
                let digest = args.next().ok_or(USAGE)?;
                if digest.len() != 64 || !digest.bytes().all(|v| v.is_ascii_hexdigit()) {
                    return Err("Expected the SHA-256 of the reviewed action manifest.".into());
                }
                rust_approval = Some(digest.to_ascii_lowercase());
            }
            "--adapter-host" | "--adapter-access" => host_adapters.push((
                arg == "--adapter-access",
                PathBuf::from(args.next().ok_or(USAGE)?),
                PathBuf::from(args.next().ok_or(USAGE)?),
                args.next().ok_or(USAGE)?,
            )),
            "--adapter-runtime" => adapter_plans.push((
                PathBuf::from(args.next().ok_or(USAGE)?),
                PathBuf::from(args.next().ok_or(USAGE)?),
                args.next().ok_or(USAGE)?,
                None,
            )),
            "--desktop" => desktop = true,
            #[cfg(all(windows, target_arch = "x86_64"))]
            "--reopen-desktop" => {
                reopen = Some(
                    args.next()
                        .and_then(|s| s.parse::<u32>().ok())
                        .ok_or(USAGE)?,
                )
            }
            "--adapter-editor" => {
                let (_, _, _, editor) = adapter_plans.last_mut().ok_or(USAGE)?;
                if editor.replace(args.next().ok_or(USAGE)?).is_some() {
                    return Err(USAGE.into());
                }
            }
            "--adapter-fixture" => adapter_fixtures.push((
                PathBuf::from(args.next().ok_or(USAGE)?),
                PathBuf::from(args.next().ok_or(USAGE)?),
            )),
            "--list-midi-ports" if env::args().len() == 2 => {
                println!("{}", json!(session::midi_ports::discover()?));
                return Ok(());
            }
            "--allow-midi" => midi_ports.push(args.next().ok_or(USAGE)?),
            "--media-dir" => media_dirs.push(PathBuf::from(args.next().ok_or(USAGE)?)),
            "--vst3-dir" | "--clap-dir" | "--vst2-dir" => {
                use model::plugins::PluginFormat;
                let format = match arg.as_str() {
                    "--vst2-dir" => PluginFormat::Vst2,
                    "--clap-dir" => PluginFormat::Clap,
                    _ => PluginFormat::Vst3,
                };
                plugin_dirs.push((
                    std::path::absolute(args.next().ok_or(USAGE)?).map_err(|e| e.to_string())?,
                    format,
                ));
            }
            "--allow-audio-input" => allow_audio_input = true,
            "--allow-audio-recording" => allow_audio_recording = true,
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
    let file = file.ok_or(USAGE)?;
    let credentials = match (managed, token) {
        (Some(id), Some(secret))
            if id.len() == 34
                && id.starts_with("s_")
                && id[2..].bytes().all(|b| b.is_ascii_hexdigit())
                && secret.len() == 64
                && secret.bytes().all(|b| b.is_ascii_hexdigit())
                && port == 0
                && !desktop
                && file.is_absolute() =>
        {
            #[cfg(all(windows, target_arch = "x86_64"))]
            velto_local::isolate_standard_pipes()?;
            Some((id, secret))
        }
        (None, _) if port != 0 && !create => None,
        _ => {
            return Err(
                "Invalid managed launch. Use open_session or specify a nonzero port.".into(),
            );
        }
    };
    if rust_approval.is_some() && (actions.is_none() || credentials.is_some()) {
        return Err(
            "Rust extension approval requires an explicit local --actions manifest.".into(),
        );
    }
    if claim_owner && (!create || credentials.is_none()) {
        return Err("Ownership requires a new managed project.".into());
    }
    let created = create
        .then(|| session::Session::create_managed(&file))
        .transpose()?;
    let path = file
        .canonicalize()
        .map_err(|e| format!("Unable to open project · {e}"))?;
    if package_workspace::internal(&path) {
        return Err("Open the .veltopack file instead of its private workspace.".into());
    }
    let package = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("veltopack"));
    if !path.is_file() || !package {
        return Err("Expected a .veltopack project file".into());
    }
    #[cfg(all(windows, target_arch = "x86_64"))]
    let launch = {
        // The launcher cannot attest to manually supplied adapter privileges.
        let eligible = desktop
            && adapter_fixtures.is_empty()
            && adapter_plans.is_empty()
            && host_adapters.is_empty();
        let mut launch = None;
        if eligible {
            if let Some(manifest) = &mut actions {
                *manifest = manifest.canonicalize().map_err(|e| e.to_string())?;
            }
            let permissions = json!([
                actions,
                rust_approval,
                allow_audio_input,
                allow_audio_recording,
                midi_ports,
                media_dirs,
                plugin_dirs
            ]);
            launch = Some(desktop::Launch::new(&path, &config, &permissions)?);
        }
        if let Some(pid) = reopen {
            let mut request = launch.ok_or("Unsupported desktop launch options.")?;
            request.manifest = actions
                .as_deref()
                .map(|path| {
                    session::Session::desktop_manifest_stamp(path, rust_approval.as_deref())
                })
                .transpose()?;
            return desktop::reopen(port, pid, request);
        }
        launch
    };
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
        .map_err(|e| format!("Unable to bind port {port} · {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let lease = project_lock::ProjectLock::acquire(&path)?;
    let (workspace, recovery) = if credentials.is_some() {
        package_workspace::Workspace::open_for_session(&path)?
    } else {
        (package_workspace::Workspace::open(&path)?, None)
    };
    let (tx, rx) = mpsc::sync_channel::<Call>(32);
    #[cfg(all(windows, target_arch = "x86_64"))]
    if let Some(launch) = launch {
        desktop::listen(port, launch, tx.clone())
            .map_err(|e| format!("Could not establish the private desktop channel: {e}"))?;
    }
    eprintln!(
        "Velto  ·  ws://127.0.0.1:{port}{ENDPOINT}  ·  {}",
        path.display()
    );
    let project = workspace.project();
    let mut session = session::Session::open(project.to_owned(), config);
    session.allow_midi_ports(midi_ports)?;
    if workspace.mode() == "copy" {
        let media = project.with_file_name("Media");
        if media.is_dir() {
            media_dirs.push(media);
        }
    }
    session.allow_media_dirs(media_dirs)?;
    session.attach_project(path, lease, Some(workspace), credentials, port);
    session.set_recovery(recovery);
    if let Some(created) = created {
        session.verify_creation(created, claim_owner)?;
    }
    session.discovery.set_roots(plugin_dirs);
    if !desktop {
        session.restore_launch_folders();
    }
    session.allow_audio_input(allow_audio_input || allow_audio_recording);
    session.allow_audio_recording(allow_audio_recording);
    for (store, result) in adapter_fixtures {
        session.bind_adapter_fixture(store, &result)?;
    }
    for (store, plan, pin, editor) in adapter_plans {
        session.bind_adapter_runtime(store, &plan, &pin, editor.as_deref())?;
    }
    for (access, store, path, pin) in host_adapters {
        session.bind_adapter_host(store, &path, &pin, access)?;
    }
    if let Some(path) = actions {
        match rust_approval {
            Some(approval) => session.trust_rust_actions(path, approval)?,
            None => session.trust_actions(path)?,
        }
    }
    if desktop {
        session
            .launch_desktop(port)
            .map_err(|e| format!("Could not launch the desktop: {e}"))?;
    }
    let admission = Arc::new(admission::Admission::default());
    let incoming = admission.clone();
    thread::spawn(move || {
        let tx = Arc::new(tx);
        for (id, stream) in (1u64..).zip(listener.incoming().flatten()) {
            if Arc::strong_count(&tx) > 32 {
                continue;
            }
            let tx = tx.clone();
            let gate = incoming.clone();
            thread::spawn(move || client(stream, &tx, id, &gate));
        }
    });

    if let Some(row) = session.managed_row() {
        use std::io::Write;
        writeln!(
            std::io::stdout().lock(),
            "{}",
            json!({"ok":true,"result":row})
        )
        .map_err(|e| e.to_string())?;
    }
    // One owner serializes every read and mutation. Audio consumes prepared plans independently.
    loop {
        session.poll();
        // Drain disconnects before deciding who still owns the project.
        if let Ok(call) = rx.try_recv() {
            call.handle(&mut session);
            continue;
        }
        if admission.close_if_idle(|| session.managed_exit()) {
            return Ok(());
        }
        match rx.recv_timeout(session.control_timeout()) {
            Ok(call) => call.handle(&mut session),
            Err(mpsc::RecvTimeoutError::Timeout) => (),
            Err(_) => return Err("Connection service stopped".into()),
        }
    }
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            if env::args_os().any(|arg| arg == "--managed") {
                println!("{}", json!({"ok":false,"code":"open_failed","error":e}));
            }
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
