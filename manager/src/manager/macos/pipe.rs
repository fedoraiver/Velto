//! One elected server serializes requests and owns the protected registry.
use super::{Directory, Error, Request, Result, reply, start_server};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    io, thread,
    time::{Duration, Instant},
};
use velto_local::manager::{Channel, Service};

const HANDSHAKE: Duration = Duration::from_secs(4);
const IDLE: Duration = Duration::from_secs(30);
const TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    build: Value,
    request: Request,
}

fn dispatch(bytes: &[u8], serve: impl FnOnce(Request) -> Result<Value>) -> Result<Value> {
    let envelope: Envelope = serde_json::from_slice(bytes)
        .map_err(|_| Error::new("bad_request", "Invalid session management request."))?;
    if envelope.build != crate::model::build_info() {
        return Err(Error::build());
    }
    serve(envelope.request)
}

fn respond(mut channel: Channel, serve: impl FnOnce(Request) -> Result<Value>) -> io::Result<()> {
    channel.send(&serde_json::to_vec(&crate::model::build_info())?, HANDSHAKE)?;
    let answer = reply(dispatch(&channel.receive(HANDSHAKE)?, serve));
    channel.send(&serde_json::to_vec(&answer)?, HANDSHAKE)
}

pub fn run() -> Result<()> {
    let listener = Service::Manager.listen()?;
    // Keep a corrupt registration file intact and report the error to the
    // caller. Never silently start with an empty directory after a read error.
    let mut directory = Directory::load();
    let mut idle = Instant::now();
    loop {
        if let Ok(dir) = &directory {
            dir.backend.reap();
        }
        if idle.elapsed() >= IDLE {
            // A failed save can leave a live, undisclosed engine in memory.
            // Keep its registration until it exits or can be committed.
            if let Ok(dir) = &mut directory
                && dir.dirty
                && dir.refresh().is_err()
                && !dir.entries.is_empty()
            {
                idle = Instant::now();
            } else {
                return Ok(());
            }
        }
        match listener.accept() {
            Ok(Some(channel)) => {
                let _ = respond(channel, |request| {
                    let result = match &mut directory {
                        Ok(dir) => dir.handle(request),
                        Err(_) => Err(Error::new(
                            "manager_io",
                            "Cannot load the protected session registry.",
                        )),
                    };
                    idle = Instant::now();
                    result
                });
                if directory.is_err() {
                    return Ok(());
                }
            }
            // Denials, disconnects and malformed peers do not stop the server.
            Ok(None) | Err(_) => thread::sleep(Duration::from_millis(25)),
        }
    }
}

pub fn exchange(request: Request) -> Result<Value> {
    let deadline = Instant::now() + HANDSHAKE;
    let mut started = false;
    let mut channel = loop {
        match Service::Manager.connect() {
            Ok(channel) => break channel,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                ) && Instant::now() < deadline =>
            {
                if !started {
                    start_server()?;
                    started = true;
                }
                thread::sleep(Duration::from_millis(25));
            }
            Err(e) => return Err(e.into()),
        }
    };
    let build = crate::model::build_info();
    if channel.receive(HANDSHAKE)? != serde_json::to_vec(&build).map_err(io::Error::other)? {
        return Err(Error::build());
    }
    // From here a lost reply means unknown completion. Never resend the request.
    let envelope = serde_json::to_vec(&Envelope { build, request }).map_err(io::Error::other)?;
    channel.send(&envelope, HANDSHAKE)?;
    serde_json::from_slice(&channel.receive(TIMEOUT)?)
        .map_err(|_| Error::new("manager_io", "Invalid Manager reply."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn mismatched_build_or_invalid_envelope_never_reaches_the_directory() {
        let valid = json!({"build":crate::model::build_info(),"request":{"op":"list_sessions"}});
        let bytes = |v: &Value| serde_json::to_vec(v).unwrap();
        for invalid in [
            json!({"build":null,"request":valid["request"]}),
            json!({"build":valid["build"],"request":valid["request"],"extra":true}),
            json!({"build":valid["build"],"request":{"op":"list_sessions","token":"private"}}),
        ] {
            assert!(dispatch(&bytes(&invalid), |_| panic!("invalid request forwarded")).is_err());
        }
        let result = dispatch(&bytes(&valid), |request| {
            assert!(matches!(request, Request::ListSessions {}));
            Ok(json!({"sessions":[]}))
        })
        .unwrap();
        assert_eq!(result["sessions"], json!([]));
    }
}
