//! On-demand functional extensions use the same filtered context and validated
//! transaction proposals as trusted local scripts. No module enters the audio graph.
mod native;
mod process;
mod wasm;

use super::{Job, MAX_OUTPUT, Reply, Request, check, validate_batch};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    io::Read,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Clone)]
pub(crate) struct Extension {
    pub path: PathBuf,
    pub sha256: String,
    pub runtime: String,
    pub id: String,
    pub version: String,
}

// A cancelled or overdue native call can outlive its job. Keep its slot until
// control actually returns, even if the caller has discarded the receiver.
static ACTIVE: AtomicUsize = AtomicUsize::new(0);
struct Permit;
impl Permit {
    fn acquire() -> Result<Self, String> {
        ACTIVE
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                (n < 4).then_some(n + 1)
            })
            .map(|_| Self)
            .map_err(|_| "All Rust extension workers are busy.".into())
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        ACTIVE.fetch_sub(1, Ordering::AcqRel);
    }
}

impl Extension {
    fn image(&self) -> Result<Vec<u8>, String> {
        const LIMIT: u64 = 64 * 1024 * 1024;
        let path = &self.path;
        let error = |_| "The approved Rust extension file is unavailable.".to_string();
        if !path.is_absolute() || path.canonicalize().map_err(error)? != *path {
            return Err("The Rust extension path changed.".into());
        }
        let file = crate::package_workspace::regular_member(path).map_err(error)?;
        crate::media::access::check_handle(&file, path).map_err(error)?;
        let len = file.metadata().map_err(error)?.len();
        if !(1..=LIMIT).contains(&len) {
            return Err("Rust extension files must be between 1 byte and 64 MiB.".into());
        }
        let mut image = Vec::new();
        image
            .try_reserve_exact(len as usize + 1)
            .map_err(|_| "Cannot reserve the Rust extension image.")?;
        file.take(len + 1).read_to_end(&mut image).map_err(error)?;
        if image.len() as u64 != len || format!("{:x}", Sha256::digest(&image)) != self.sha256 {
            return Err("The Rust extension changed. Review it again before running.".into());
        }
        Ok(image)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Response {
    abi: u32,
    ok: bool,
    reply: Option<Value>,
    error: Option<String>,
}

fn decode(output: &[u8]) -> Reply {
    if output.len() > MAX_OUTPUT {
        return Err("Rust extension response exceeds 1 MiB.".into());
    }
    let envelope: Response = serde_json::from_slice(output)
        .map_err(|e| format!("Invalid Rust extension response: {e}"))?;
    match envelope {
        Response {
            abi: 1,
            ok: true,
            reply: Some(batch),
            error: None,
        } => validate_batch(batch),
        Response {
            abi: 1,
            ok: false,
            reply: None,
            error: Some(message),
        } => Err(message.chars().take(1024).collect()),
        _ => Err("Invalid Rust extension ABI or result.".into()),
    }
}

#[derive(serde::Serialize)]
struct Invocation {
    abi: u32,
    id: String,
    context: Value,
    args: Value,
}

pub(crate) fn launch(
    extension: Extension,
    id: String,
    context: Value,
    args: Value,
    timeout_ms: u64,
) -> Result<Job, String> {
    if !context.is_object() || !args.is_object() || !(1..=60_000).contains(&timeout_ms) {
        return Err("Invalid Rust extension invocation.".into());
    }
    let permit = Permit::acquire()?;
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let cancelled = Arc::<AtomicBool>::default();
    let flag = Arc::clone(&cancelled);
    let (send, receive) = mpsc::channel();
    let (_, requests) = mpsc::sync_channel(1);
    thread::Builder::new()
        .name("velto-extension".into())
        .spawn(move || {
            let _permit = permit;
            let result = (|| -> Reply {
                check(&flag, deadline)?;
                let mut request = Request(Vec::new());
                serde_json::to_writer(
                    &mut request,
                    &Invocation {
                        abi: 1,
                        id,
                        context,
                        args,
                    },
                )
                .map_err(|e| e.to_string())?;
                let image = extension.image()?;
                check(&flag, deadline)?;
                let call = match extension.runtime.as_str() {
                    "wasm" => wasm::run,
                    "native" => native::run,
                    "process" => process::run,
                    _ => return Err("Unknown Rust extension runtime.".into()),
                };
                let output = call(&image, &request.0, &flag, deadline)?;
                check(&flag, deadline)?;
                decode(&output)
            })();
            let _ = send.send(result);
        })
        .map_err(|e| e.to_string())?;
    Ok(Job {
        cancelled,
        requests,
        replies: Some(receive),
        deadline: Some(deadline),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rust_extension_rejects_unversioned_or_ambiguous_proposals() {
        let reply = json!({"result":42,"actions":[],"edits":[],"logs":[]});
        let valid = json!({"abi":1,"ok":true,"reply":reply});
        let parse = |v: Value| decode(&serde_json::to_vec(&v).unwrap());
        assert_eq!(parse(valid).unwrap(), reply);
        for invalid in [
            json!({"abi":2,"ok":true,"reply":reply}),
            json!({"abi":1,"ok":true,"reply":reply,"error":"also failed"}),
            json!({"abi":1,"ok":true,"reply":{"result":null}}),
            json!({"abi":1,"ok":false,"reply":reply}),
        ] {
            assert!(parse(invalid).is_err());
        }
        assert!(decode(&vec![0; MAX_OUTPUT + 1]).is_err());
    }
}
