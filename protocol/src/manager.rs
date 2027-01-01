//! Managed session discovery and lifecycle. Project operations stay on the bound WebSocket.
#[cfg(target_os = "macos")]
pub mod macos;

use serde_json::Value;
use std::{
    env,
    io::{self, BufRead, BufReader, Read, Write},
    path::Path,
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

pub fn is_operation(op: &str) -> bool {
    matches!(
        op,
        "list_sessions" | "open_session" | "show_session" | "close_session"
    )
}

/// Only the outer package identifies a managed project, including during bind.
pub fn is_package_path(project: &str) -> bool {
    let path = Path::new(project);
    path.is_absolute()
        && !project.contains('\0')
        && path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("veltopack"))
        && path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| !name.contains(':') && project.ends_with(name))
}

/// Validate the wire format only. The engine authenticates the bearer on every bind.
pub fn valid_credential(value: &Value) -> bool {
    value.as_str().is_some_and(|s| {
        s.len() == 64
            && s.bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
    })
}

/// A local endpoint from a verified manager reply.
#[derive(Clone, Copy)]
pub struct Endpoint {
    port: u16,
    pid: u32,
}

impl Endpoint {
    pub fn port(self) -> u16 {
        self.port
    }

    pub fn from_row(row: &Value) -> Option<Self> {
        let port = u16::try_from(row["port"].as_u64()?).ok()?;
        let pid = u32::try_from(row["pid"].as_u64()?).ok()?;
        (port != 0 && pid != 0).then_some(Self { port, pid })
    }

    /// Verify the server side of the established socket before any bind or
    /// credential exchange. A listening port can change owners after discovery.
    pub fn connect(self, source: &'static str) -> Result<crate::Client, String> {
        #[cfg(windows)]
        {
            let client = crate::Client::connect_as(self.port, source)?;
            let local = client.0.get_ref().local_addr().map_err(|e| e.to_string())?;
            if !self.owns_connection(local.port()) {
                return Err("Cannot verify the managed engine process.".into());
            }
            Ok(client)
        }
        #[cfg(target_os = "macos")]
        {
            let client = crate::Client::connect_as(self.port, source)?;
            macos::check_connection(client.0.get_ref(), self.pid, None)
                .map_err(|_| "Cannot verify the managed engine process.")?;
            Ok(client)
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            let _ = (self.port, self.pid, source);
            Err("Managed endpoint verification requires Windows or macOS.".into())
        }
    }

    #[cfg(windows)]
    fn owns_connection(self, client: u16) -> bool {
        #[link(name = "iphlpapi")]
        unsafe extern "system" {
            fn GetExtendedTcpTable(
                table: *mut std::ffi::c_void,
                bytes: *mut u32,
                order: i32,
                family: u32,
                class: i32,
                reserved: u32,
            ) -> u32;
        }
        const AF_INET: u32 = 2;
        const TCP_TABLE_OWNER_PID_CONNECTIONS: i32 = 4;
        const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
        let mut bytes = 16384u32;
        for _ in 0..4 {
            let mut table = vec![0u32; (bytes as usize).div_ceil(4)];
            // SAFETY: DWORD-aligned, writable storage covers the supplied
            // byte count. The API writes the required size on a short buffer.
            let status = unsafe {
                GetExtendedTcpTable(
                    table.as_mut_ptr().cast(),
                    &mut bytes,
                    0,
                    AF_INET,
                    TCP_TABLE_OWNER_PID_CONNECTIONS,
                    0,
                )
            };
            match status {
                ERROR_INSUFFICIENT_BUFFER => continue,
                0 => return self.matches_table(&table, client),
                _ => return false,
            }
        }
        false
    }

    #[cfg(any(windows, test))]
    fn matches_table(self, table: &[u32], client: u16) -> bool {
        const MIB_TCP_STATE_ESTAB: u32 = 5;
        // MIB_TCPTABLE_OWNER_PID contains a count followed by six DWORDs
        // per IPv4 row. Both ports are in network byte order.
        let Some((&count, rows)) = table.split_first() else {
            return false;
        };
        let loopback = u32::from_ne_bytes(std::net::Ipv4Addr::LOCALHOST.octets());
        let rows = rows.chunks_exact(6);
        count as usize <= rows.len()
            && rows.take(count as usize).any(|row| {
                row[0] == MIB_TCP_STATE_ESTAB
                    && row[1] == loopback
                    && row[3] == loopback
                    && u16::from_be(row[2] as u16) == self.port
                    && u16::from_be(row[4] as u16) == client
                    && row[5] == self.pid
            })
    }
}

/// Send one JSON line to the matching sibling Manager and unwrap its result.
/// Never retry a lifecycle operation: a timed-out open or close may have succeeded.
pub fn request(value: Value) -> Result<Value, String> {
    let mut response = request_envelope(value)?;
    if response["ok"] == true {
        Ok(response["result"].take())
    } else {
        Err(format!(
            "{}: {}",
            response["code"].as_str().unwrap(),
            response["error"].as_str().unwrap()
        ))
    }
}

/// Preserve manager error codes (for example, busy) for CLI and MCP callers.
pub fn request_envelope(mut value: Value) -> Result<Value, String> {
    if value["create"] == true {
        validate(&value)?;
        let path = Path::new(value["project"].as_str().unwrap());
        // The leaf must not exist. Resolve only its parent, as the manager does.
        let parent = path
            .parent()
            .ok_or("Missing project directory.")?
            .canonicalize()
            .map_err(|_| "Cannot resolve the project directory.")?;
        let target = parent.join(path.file_name().ok_or("Missing project name.")?);
        value["project"] = Value::String(
            target
                .to_str()
                .ok_or("Expected a UTF-8 project path.")?
                .into(),
        );
    }
    let manager = env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name(format!("velto-manager{}", env::consts::EXE_SUFFIX));
    dispatch(value, |flag, input, timeout| {
        run(&manager, flag, input, timeout)
    })
}

fn dispatch(
    value: Value,
    mut invoke: impl FnMut(&str, Option<Value>, Duration) -> Result<Value, String>,
) -> Result<Value, String> {
    validate(&value)?;
    let build = invoke("--build-info", None, Duration::from_secs(5))?;
    if build != crate::build_info() {
        return Err("The adjacent velto-manager belongs to a different build.".into());
    }
    let open = value["op"] == "open_session";
    let created = (value["create"] == true).then(|| value["project"].clone());
    let expected = value.get("expected_project_id").cloned();
    let claim = value["claim_owner"] == true;
    #[cfg(target_os = "macos")]
    let timeout = velto_local::manager::REQUEST_TIMEOUT;
    #[cfg(not(target_os = "macos"))]
    let timeout = Duration::from_secs(30);
    let reply = envelope(invoke("--request", Some(value), timeout)?)?;
    let result = &reply["result"];
    if reply.get("credential").is_some()
        || result["sessions"]
            .as_array()
            .is_some_and(|rows| rows.iter().any(|row| row.get("credential").is_some()))
    {
        return Err("Unexpected credential in manager reply.".into());
    }
    if open && reply["ok"] == true {
        if result["build"] != crate::build_info()
            || Endpoint::from_row(result).is_none()
            || !result["project"].as_str().is_some_and(is_package_path)
            || !result["session_id"]
                .as_str()
                .is_some_and(|s| !s.trim().is_empty())
            || !result["reused"].is_boolean()
            || expected.as_ref().is_some_and(|id| {
                result["project_id"] != *id
                    || result["desktop"] != true
                    || !result["desktop_pid"]
                        .as_u64()
                        .is_some_and(|pid| (1..=u32::MAX as u64).contains(&pid))
            })
            || created
                .is_some_and(|project| result["reused"] != false || result["project"] != project)
            || claim != result.get("credential").is_some()
            || (claim && !valid_credential(&result["credential"]))
        {
            return Err("Invalid open_session reply. Check list_sessions before retrying.".into());
        }
    } else if result.get("credential").is_some() {
        return Err("Unexpected credential in manager reply.".into());
    }
    Ok(reply)
}

fn envelope(response: Value) -> Result<Value, String> {
    match response["ok"].as_bool() {
        Some(true) if response.get("result").is_some() => Ok(response),
        Some(false) if response["code"].is_string() && response["error"].is_string() => {
            Ok(response)
        }
        _ => Err("Invalid manager reply.".into()),
    }
}

fn validate(value: &Value) -> Result<(), String> {
    let op = value["op"].as_str().unwrap_or_default();
    if !is_operation(op) {
        return Err("Expected list_sessions, open_session, show_session or close_session.".into());
    }
    let allowed: &[&str] = match op {
        "list_sessions" => &[],
        "open_session" => {
            let absolute = |v: &Value| v.as_str().is_some_and(|s| Path::new(s).is_absolute());
            if !value["project"].as_str().is_some_and(is_package_path)
                || !value["desktop"].is_boolean()
                || value.get("create").is_some_and(|v| !v.is_boolean())
                || value.get("settings").is_some_and(|v| !absolute(v))
                || value
                    .get("media_dirs")
                    .is_some_and(|v| !v.as_array().is_some_and(|dirs| dirs.iter().all(absolute)))
            {
                return Err("open_session expects an absolute .veltopack path, a desktop boolean, optional create boolean and absolute settings and media_dirs paths if supplied.".into());
            }
            if value.get("expected_project_id").is_some_and(|id| {
                !id.as_str().is_some_and(crate::identifier)
                    || value["create"] == true
                    || value["desktop"] != true
            }) {
                return Err(
                    "Expected a project ID for opening an existing package on the desktop.".into(),
                );
            }
            if value.get("claim_owner").is_some_and(|v| !v.is_boolean())
                || (value["claim_owner"] == true
                    && (value["create"] != true || value["desktop"] != false))
            {
                return Err("claim_owner must be a boolean and requires create:true, desktop:false and a new .veltopack when enabled.".into());
            }
            &[
                "project",
                "expected_project_id",
                "desktop",
                "create",
                "claim_owner",
                "settings",
                "media_dirs",
            ]
        }
        _ => {
            if !value["session_id"]
                .as_str()
                .is_some_and(|id| !id.trim().is_empty())
            {
                return Err("Expected a nonempty session_id.".into());
            }
            &["session_id"]
        }
    };
    if let Some(key) = value
        .as_object()
        .unwrap()
        .keys()
        .find(|k| *k != "op" && !allowed.contains(&k.as_str()))
    {
        return Err(format!("Unexpected {op} argument '{key}'."));
    }
    Ok(())
}

/// Check a sibling before passing it a project path or a session secret.
pub fn verify_engine_build(engine: &Path) -> Result<(), String> {
    let build = run(engine, "--build-info", None, Duration::from_secs(5))?;
    if build != crate::build_info() {
        return Err("The adjacent velto-engine belongs to a different build.".into());
    }
    Ok(())
}

fn run(
    executable: &Path,
    flag: &str,
    input: Option<Value>,
    timeout: Duration,
) -> Result<Value, String> {
    let mut command = Command::new(executable);
    command
        .arg(flag)
        .env_remove("VELTO_MANAGER_TOKEN")
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = command
        .spawn()
        .map_err(|e| format!("Cannot start {} {flag}: {e}", executable.display()))?;
    let deadline = Instant::now() + timeout;
    let stdin = child.stdin.take();
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    // Both pipe directions can block. Drain stdout before waiting for exit, and
    // stop at the first line even if a long-lived descendant inherited the pipe.
    let exchange = move || -> io::Result<Vec<u8>> {
        if let (Some(mut stdin), Some(input)) = (stdin, input) {
            writeln!(stdin, "{input}")?;
        }
        let mut line = Vec::new();
        BufReader::new(stdout)
            .take(8 * 1024 * 1024)
            .read_until(b'\n', &mut line)?;
        Ok(line)
    };
    let wait = || -> Result<Value, String> {
        thread::Builder::new()
            .spawn(move || {
                let _ = tx.send(exchange());
            })
            .map_err(|e| e.to_string())?;
        let name = executable
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Velto");
        let timed_out = || {
            if flag == "--request" {
                format!("{name} {flag} timed out. Check list_sessions before retrying.")
            } else {
                format!("{name} {flag} timed out.")
            }
        };
        let line = rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .map_err(|_| timed_out())?
            .map_err(|e| format!("{name} {flag} pipe failed: {e}"))?;
        let status = loop {
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                break status;
            }
            if Instant::now() >= deadline {
                return Err(timed_out());
            }
            thread::sleep(Duration::from_millis(5));
        };
        let reply: Value = serde_json::from_slice(&line)
            .map_err(|e| format!("Invalid {name} {flag} reply ({status}): {e}"))?;
        if !status.success() && !(flag == "--request" && reply["ok"] == false) {
            return Err(format!("{name} {flag} failed ({status})."));
        }
        Ok(reply)
    };
    let reply = wait();
    if reply.is_err() && child.kill().is_ok() {
        let _ = child.wait();
    }
    reply
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn requires_the_server_pid_and_both_ports_on_the_same_established_loopback_connection() {
        for pid in [json!(0), json!(null), json!("501"), json!(u64::MAX)] {
            assert!(Endpoint::from_row(&json!({"pid":pid,"port":41})).is_none());
        }
        let endpoint = Endpoint::from_row(&json!({"pid":501,"port":41})).unwrap();
        let addr = u32::from_ne_bytes([127, 0, 0, 1]);
        let table = [
            1,
            5,
            addr,
            41u16.to_be().into(),
            addr,
            52000u16.to_be().into(),
            501,
        ];
        assert!(endpoint.matches_table(&table, 52000));
        assert!(!endpoint.matches_table(&table, 52001));
        assert!(!endpoint.matches_table(&table[..6], 52000));
        for (index, wrong) in [
            (0, 0),
            (1, 2),
            (2, 0),
            (3, 42u16.to_be().into()),
            (4, 0),
            (6, 502),
        ] {
            let mut changed = table;
            changed[index] = wrong;
            assert!(!endpoint.matches_table(&changed, 52000));
        }
    }

    #[test]
    fn checks_the_build_before_forwarding_and_never_retries_a_timeout() {
        let close = json!({"op":"close_session","session_id":"s"});
        let mismatch = dispatch(close.clone(), |flag, input, _| {
            assert_eq!(flag, "--build-info");
            assert_eq!(input, None);
            Ok(json!({"id":"stale"}))
        });
        assert!(mismatch.is_err());
        let mut flags = Vec::new();
        let timeout = dispatch(close.clone(), |flag, input, _budget| {
            flags.push(flag.to_owned());
            if flag == "--build-info" {
                return Ok(crate::build_info());
            }
            #[cfg(target_os = "macos")]
            assert_eq!(_budget, Duration::from_secs(105));
            assert_eq!(input.as_ref(), Some(&close));
            Err("timed out".into())
        });
        assert_eq!(timeout.unwrap_err(), "timed out");
        assert_eq!(flags, ["--build-info", "--request"]);
    }

    #[test]
    fn saved_as_requires_the_expected_identity_and_a_desktop_process() {
        let path = env::current_dir().unwrap().join("Independent.veltopack");
        let request = json!({"op":"open_session","project":path,"desktop":true,"expected_project_id":"independent"});
        let reply = json!({"project":path,"project_id":"independent","desktop":true,"desktop_pid":751,
            "pid":501,"session_id":"b","port":41,"build":crate::build_info(),"reused":false});
        let run = |row: Value| {
            dispatch(request.clone(), |flag, input, _| {
                if flag == "--build-info" {
                    return Ok(crate::build_info());
                }
                assert_eq!(input.as_ref(), Some(&request));
                Ok(json!({"ok":true,"result":row}))
            })
        };
        assert!(run(reply.clone()).is_ok());
        for (field, wrong) in [
            ("project_id", json!("original")),
            ("desktop", json!(false)),
            ("desktop_pid", json!(0)),
            ("desktop_pid", Value::Null),
        ] {
            let mut bad = reply.clone();
            bad[field] = wrong;
            assert!(run(bad).is_err());
        }
        for (field, wrong) in [
            ("create", json!(true)),
            ("desktop", json!(false)),
            ("expected_project_id", json!("")),
        ] {
            let mut bad = request.clone();
            bad[field] = wrong;
            assert!(validate(&bad).is_err());
        }
    }

    #[test]
    fn opening_and_creating_require_outer_packages_and_preserve_local_grants() {
        let directory = env::current_dir().unwrap();
        let package = directory.join("Mix.VELTOPACK");
        for create in [false, true] {
            for desktop in [false, true] {
                let request = json!({"op":"open_session","project":package,"desktop":desktop,
                    "create":create,"settings":directory.join("local.json"),"media_dirs":[directory]});
                for name in [
                    "project.velto",
                    "Mix.veltopack/.",
                    "Mix.veltopack/",
                    "x:stream.veltopack",
                ] {
                    let mut invalid = request.clone();
                    invalid["project"] = json!(directory.join(name));
                    assert!(
                        dispatch(invalid, |_, _, _| panic!("invalid project forwarded")).is_err()
                    );
                }
                let check = |reused: bool, project: &Path, session_id: &str| {
                    dispatch(request.clone(), |flag, input, _| {
                        if flag == "--build-info" {
                            return Ok(crate::build_info());
                        }
                        assert_eq!(input.as_ref(), Some(&request));
                        Ok(
                            json!({"ok":true,"result":{"project":project,"session_id":session_id,
                            "pid":501,"port":41,"build":crate::build_info(),"reused":reused}}),
                        )
                    })
                };
                assert!(check(false, &package, "s").is_ok());
                assert_eq!(check(true, &package, "s").is_ok(), !create);
                assert!(check(false, &package, " ").is_err());
                assert!(check(false, &directory.join("project.velto"), "s").is_err());
                if create {
                    assert!(check(false, &directory.join("Other.veltopack"), "s").is_err());
                }
            }
        }
    }

    #[test]
    fn owner_claims_require_exclusive_headless_creation_and_a_private_reply() {
        let path = env::current_dir().unwrap().join("new.veltopack");
        let claim = json!({"op":"open_session","project":path,"desktop":false,"create":true,"claim_owner":true});
        for (field, value) in [
            ("desktop", json!(true)),
            ("create", json!(false)),
            ("claim_owner", json!(1)),
            ("project", json!(path.with_extension("velto"))),
        ] {
            let mut bad = claim.clone();
            bad[field] = value;
            assert!(dispatch(bad, |_, _, _| panic!()).is_err());
        }
        let check = |request: Value, reused: bool, credential: Value| {
            dispatch(request, |flag, _, _| {
                if flag == "--build-info" {
                    return Ok(crate::build_info());
                }
                Ok(
                    json!({"ok":true,"result":{"project":path,"session_id":"s","build":crate::build_info(),
                    "pid":501,"port":41,"reused":reused,"credential":credential}}),
                )
            })
        };
        let secret = json!("b".repeat(64));
        assert!(check(claim.clone(), false, secret.clone()).is_ok());
        assert!(check(claim.clone(), true, secret.clone()).is_err());
        let mut unclaimed = claim.clone();
        unclaimed["claim_owner"] = json!(false);
        assert!(check(unclaimed, false, secret.clone()).is_err());
        assert!(check(claim, false, json!("G".repeat(64))).is_err());
        assert!(check(json!({"op":"list_sessions"}), false, secret).is_err());
    }

    #[test]
    fn lifecycle_commands_cannot_carry_control_credentials_or_force_flags() {
        for invalid in [
            json!({"op":"manage_session","token":"x"}),
            json!({"op":"bind_session"}),
            json!({"op":"list_sessions","token":"x"}),
            json!({"op":"close_session","session_id":"s","force":true}),
            json!({"op":"show_session","session_id":"  "}),
            json!({"op":"open_session","project":"relative.veltopack","desktop":false}),
        ] {
            assert!(validate(&invalid).is_err());
        }
        let path = env::current_dir().unwrap().join("test.veltopack");
        assert!(validate(&json!({"op":"open_session","project":path,"desktop":true,"media_dirs":["relative"]})).is_err());
        for valid in [
            json!({"op":"list_sessions"}),
            json!({"op":"open_session","project":path,"desktop":false,"create":true,"media_dirs":[path.parent().unwrap()]}),
            json!({"op":"show_session","session_id":"s"}),
            json!({"op":"close_session","session_id":"s"}),
        ] {
            validate(&valid).unwrap();
        }
    }

    #[test]
    fn manager_envelope_preserves_error_codes_and_rejects_invalid_replies() {
        let busy = json!({"ok":false,"code":"busy","error":"In use"});
        assert_eq!(envelope(busy.clone()).unwrap(), busy);
        assert!(envelope(json!({"ok":true,"result":{"sessions":[]}})).is_ok());
        assert!(envelope(json!({"ok":true})).is_err());
        assert!(envelope(json!({"ok":false,"error":"failed"})).is_err());
    }
}
