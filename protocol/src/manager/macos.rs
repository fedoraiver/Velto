//! Authenticate the established connection before sending credentials.
use serde::{Deserialize, Serialize};
use std::{
    io,
    net::{Ipv4Addr, TcpStream},
    time::{Duration, Instant},
};
use velto_local::manager::{Program, Service, verify};

unsafe extern "C" {
    fn velto_owns_connection(pid: i32, server: u16, client: u16) -> i32;
}

fn owns(stream: &TcpStream, pid: u32) -> io::Result<bool> {
    let server = stream.peer_addr()?;
    let client = stream.local_addr()?;
    if server.ip() != Ipv4Addr::LOCALHOST
        || client.ip() != Ipv4Addr::LOCALHOST
        || !(1..=i32::MAX as u32).contains(&pid)
    {
        return Ok(false);
    }
    // SAFETY: only scalar values cross the ABI, both ports are in host order.
    Ok(unsafe { velto_owns_connection(pid as i32, server.port(), client.port()) } == 1)
}

/// Call after the WebSocket upgrade, so the server has accepted this socket.
/// The upgrade carries no private data. Never reconnect after verification.
pub fn check_connection(stream: &TcpStream, pid: u32, created: Option<u64>) -> io::Result<()> {
    let start = verify(pid, Program::Engine, None)?;
    if created.is_some_and(|t| t != start)
        || !owns(stream, pid)?
        || verify(pid, Program::Engine, None)? != start
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(())
}

/// Only the private desktop listens for this request. Save As needs an
/// acknowledgement from a focused root editing the expected project.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Focus {
    build: serde_json::Value,
    pub expected: Option<String>,
}

impl Focus {
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let command: Self = serde_json::from_slice(bytes).ok()?;
        (command.build == crate::build_info()
            && command.expected.as_deref().is_none_or(crate::identifier))
        .then_some(command)
    }
}

pub fn focus(pid: u32, expected: Option<&str>) -> io::Result<bool> {
    let deadline = Instant::now() + Duration::from_secs(10);
    // A new window may still be initializing. Retry only discovery, never
    // replay an activation or any request to create or open a package.
    let mut channel = loop {
        match Service::Desktop(pid).connect() {
            Ok(channel) => break channel,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                ) && Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(e),
        }
    };
    let command = Focus {
        build: crate::build_info(),
        expected: expected.map(str::to_owned),
    };
    channel.send(
        &serde_json::to_vec(&command)?,
        deadline.saturating_duration_since(Instant::now()),
    )?;
    Ok(channel.receive(deadline.saturating_duration_since(Instant::now()))? == b"ok")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn only_matching_builds_and_project_ids_can_request_focus() {
        let mut request = serde_json::json!({"build":crate::build_info(),"expected":"mix"});
        let decode = |r: &serde_json::Value| Focus::decode(&serde_json::to_vec(r).unwrap());
        assert_eq!(decode(&request).unwrap().expected.as_deref(), Some("mix"));
        request["expected"] = "bad/id".into();
        assert!(decode(&request).is_none());
        request["expected"] = serde_json::Value::Null;
        assert!(decode(&request).is_some());
        request["build"] = serde_json::Value::Null;
        assert!(decode(&request).is_none());
    }

    #[test]
    fn accepted_loopback_pair_requires_both_ports_and_the_expected_engine_image() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (accepted, _) = listener.accept().unwrap();
        let pid = std::process::id();
        assert!(owns(&client, pid).unwrap());
        assert!(!owns(&client, 0).unwrap());
        assert!(!owns(&client, u32::MAX).unwrap());
        // This test process owns the accepted socket but is not velto-engine.
        assert!(check_connection(&client, pid, None).is_err());
        let other = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        assert!(!owns(&other, pid).unwrap());
        drop(accepted);
    }
}
