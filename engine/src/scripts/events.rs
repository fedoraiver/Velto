//! Scripts can request bounded reads on their private pipes. The control
//! thread checks the permission for each method before returning data.
use super::*;
use crate::model::curve_io;
use serde::Deserialize;
use std::io::{BufRead, BufReader};
use std::sync::mpsc::SyncSender;

pub const MAX_READS: usize = 64;
pub const MAX_PAGE: usize = 32;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Query {
    pub since: u64,
    pub topics: Option<Vec<String>>,
    pub exclude_origin: Option<String>,
    pub limit: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resources {
    pub filter: Option<Value>,
    pub offset: Option<usize>,
    pub limit: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Parameter {
    pub address: String,
    pub beat: Option<f64>,
}

pub enum ReadQuery {
    Keymaps(crate::api::KeymapQuery),
    Parameter(Parameter),
    MediaPeaks(crate::model::media::PeakQuery),
    MediaTransients(crate::model::media::TransientQuery),
    Resources(Resources),
    Events(Query),
    Time(crate::api::TimeQuery),
    Curve(crate::api::CurveQuery),
    Transform(curve_io::Transform),
    Import(Box<curve_io::Import>),
    Export(curve_io::Export),
}

pub struct Request {
    pub query: ReadQuery,
    pub reply: SyncSender<Value>,
}

pub(super) fn exchange(
    stdin: &mut impl Write,
    stdout: impl Read,
    requests: SyncSender<Request>,
    deadline: Instant,
) -> io::Result<Vec<u8>> {
    let mut stdout = BufReader::new(stdout);
    for n in 0..=MAX_READS {
        let mut line = Vec::new();
        stdout
            .by_ref()
            .take((MAX_OUTPUT + 2) as u64)
            .read_until(b'\n', &mut line)?;
        if line.last() == Some(&b'\n') {
            line.pop();
        }
        if line.len() > MAX_OUTPUT {
            return Ok(line);
        }
        let mut rpc: Value = serde_json::from_slice(&line)?;
        if line.len() > 4096
            && !matches!(
                rpc["method"].as_str(),
                Some("curve/transform" | "curve/import" | "curve/export" | "keyboard/keymaps")
            )
        {
            return Ok(line);
        }
        let query = match rpc["method"].as_str() {
            Some("keyboard/keymaps") => {
                ReadQuery::Keymaps(serde_json::from_value(rpc["params"].take())?)
            }
            Some("parameter/get") => {
                ReadQuery::Parameter(serde_json::from_value(rpc["params"].take())?)
            }
            Some("resources/list") => {
                ReadQuery::Resources(serde_json::from_value(rpc["params"].take())?)
            }
            Some("media/transients") => {
                ReadQuery::MediaTransients(serde_json::from_value(rpc["params"].take())?)
            }
            Some("media/peaks") => {
                ReadQuery::MediaPeaks(serde_json::from_value(rpc["params"].take())?)
            }
            Some("events/read") => ReadQuery::Events(serde_json::from_value(rpc["params"].take())?),
            Some("time/convert") => ReadQuery::Time(serde_json::from_value(rpc["params"].take())?),
            Some("curve/sample") => ReadQuery::Curve(serde_json::from_value(rpc["params"].take())?),
            Some("curve/transform") => {
                ReadQuery::Transform(serde_json::from_value(rpc["params"].take())?)
            }
            Some("curve/import") => {
                ReadQuery::Import(serde_json::from_value(rpc["params"].take())?)
            }
            Some("curve/export") => {
                ReadQuery::Export(serde_json::from_value(rpc["params"].take())?)
            }
            _ => return Ok(line),
        };
        if n == MAX_READS || rpc["jsonrpc"] != "2.0" || rpc["id"] != 2 {
            return Err(io::Error::other("Invalid or excessive script reads"));
        }
        let (reply, rx) = mpsc::sync_channel(1);
        requests
            .try_send(Request { query, reply })
            .map_err(|_| io::Error::other("Event reader disconnected"))?;
        let result = rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .map_err(|_| io::Error::other("Event read cancelled or timed out"))?;
        let mut response = serde_json::to_vec(&result)?;
        response.push(b'\n');
        stdin.write_all(&response)?;
        stdin.flush()?;
    }
    unreachable!()
}
