//! The source grant exists only in Start. Opaque document bytes never use
//! the JSON frame, a component/controller reference or an editor gesture.
use super::{Binding, Call, CaptureResult, Gesture, Response, SaveMode};
use super::{Checkpoint, Device, Duration, LOAD, Store, Worker};
use crate::plugins::host::{ara::ARCHIVE_LIMIT, worker::Rack};
use crate::{
    audio::media::ara as media,
    plugins::host::ara::{Clip, Opened},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{self, Read};
use std::{
    io::Write,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

// Allow for serialization and two 64 MiB hashes without extending the
// heartbeat deadline or allowing an unbounded document call.
const SAVE: Duration = Duration::from_secs(15);

#[derive(Serialize, Deserialize)]
pub(super) enum Mode {
    Rack,
    Ara(Box<Grant>),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Grant {
    clip: Clip,
    transfer: media::Transfer,
    size: u32,
    #[serde(skip)]
    archive: Option<Vec<u8>>,
}

fn read_bytes(input: &mut impl Read, size: u32) -> io::Result<Vec<u8>> {
    if !(1..=ARCHIVE_LIMIT).contains(&size) {
        return Err(io::Error::other("Invalid ARA archive length."));
    }
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(size as usize)
        .map_err(io::Error::other)?;
    bytes.resize(size as usize, 0);
    input.read_exact(&mut bytes)?;
    Ok(bytes)
}

impl Mode {
    #[cfg(target_os = "macos")]
    pub(super) fn check_startup(&self, inherited: bool) -> Result<(), &'static str> {
        match (self, inherited) {
            (Self::Rack, false) => Ok(()),
            (Self::Ara(_), true) => crate::plugins::host::ara::availability(),
            _ => Err("Unexpected or missing ARA source grant."),
        }
    }

    pub(super) fn write_archive(&self, output: &mut impl Write) -> io::Result<()> {
        if let Self::Ara(grant) = self
            && let Some(bytes) = &grant.archive
        {
            output.write_all(bytes)?;
            output.flush()?;
        }
        Ok(())
    }

    pub(super) fn read_archive(&mut self, input: &mut impl Read) -> io::Result<()> {
        if let Self::Ara(grant) = self
            && grant.size != 0
        {
            grant.archive = Some(read_bytes(input, grant.size)?);
        }
        Ok(())
    }

    pub(super) fn open(
        self,
        devices: &[Device],
        initial: &[Option<Checkpoint>],
        generation: u64,
        rate: u32,
    ) -> Result<Option<Opened>, String> {
        let Self::Ara(grant) = self else {
            return Ok(None);
        };
        let [device] = devices else {
            return Err("ARA requires a single companion.".into());
        };
        if !initial.is_empty() {
            return Err("An insert restart cannot initialize an ARA document.".into());
        }
        let Grant {
            clip,
            transfer,
            archive,
            ..
        } = *grant;
        clip.validate(device, generation, rate, archive.as_deref())?;
        // No third-party code has run in the child. Verify the one-use
        // read-only grant against the media identity before loading a module.
        let reader = Arc::new(media::Reader::open(transfer, &clip.info)?);
        Ok(Some(Opened {
            clip,
            reader,
            archive,
        }))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) enum Reply {
    Bound,
    Saved {
        size: u32,
        digest: [u8; 32],
        #[serde(skip)]
        bytes: Vec<u8>,
    },
    Refused(String),
}

impl Reply {
    pub(super) fn saved(bytes: Vec<u8>) -> Self {
        Self::Saved {
            size: bytes.len() as u32,
            digest: Sha256::digest(&bytes).into(),
            bytes,
        }
    }
}

pub(super) fn check_call(is_ara: bool, offline: bool, call: &Call) -> io::Result<()> {
    let invalid = match call {
        // An offline document can only be polled or stopped. In particular
        // it cannot receive desktop bindings, editor or checkpoint requests.
        _ if is_ara && offline => !matches!(call, Call::Idle(None) | Call::Stop),
        Call::Archive { .. } => !is_ara,
        Call::PrepareRelease { .. }
        | Call::Mapped(_)
        | Call::Capture(_)
        | Call::CheckEditor { .. }
        | Call::Restore { .. } => is_ara,
        _ => false,
    };
    if invalid {
        return Err(io::Error::other(
            "Unexpected ARA or insert control request.",
        ));
    }
    Ok(())
}

/// The token has already been checked. Validate the request-specific envelope
/// before reading any raw data. Strip the startup proof before normal polling.
pub(super) fn read_reply(input: &mut impl Read, call: &Call, r: &mut Response) -> io::Result<()> {
    let invalid = || io::Error::other("Unexpected or incomplete ARA reply.");
    if matches!(call, Call::Archive { .. })
        && (r.infos.len() != 1
            || r.infos[0].initial.is_some()
            || r.capture_error.is_some()
            || r.editor_error.is_some()
            || r.release_error.is_some()
            || r.mapped.is_some())
    {
        return Err(invalid());
    }
    match (call, &mut r.ara) {
        (
            Call::Start {
                mode: Mode::Ara(_), ..
            },
            Some(Reply::Bound),
        ) if r.accepted
            && r.gesture.is_none()
            && r.infos.len() == 1
            && r.capture_error.is_none()
            && r.editor_error.is_none()
            && r.release_error.is_none()
            && r.mapped.is_none()
            && r.placement_failures.is_empty() =>
        {
            r.ara = None;
        }
        (
            Call::Start {
                mode: Mode::Ara(_), ..
            },
            _,
        ) => return Err(invalid()),
        (
            Call::Archive { checkpoint },
            Some(Reply::Saved {
                size,
                digest,
                bytes,
            }),
        ) if r.accepted && r.gesture.is_some() == (*checkpoint && r.infos[0].history) => {
            *bytes = read_bytes(input, *size)?;
            if Sha256::digest(&*bytes)[..] != digest[..] {
                return Err(io::Error::other("ARA archive changed in transit."));
            }
        }
        (Call::Archive { .. }, Some(Reply::Refused(reason)))
            if !r.accepted
                && r.gesture.is_none()
                && !reason.is_empty()
                && reason.len() <= 1024
                && !reason.chars().any(char::is_control) => {}
        (Call::Archive { .. }, _) => return Err(invalid()),
        (_, None) => {}
        _ => return Err(invalid()),
    }
    Ok(())
}

/// The owner holds the processing gate. Read the archive first so a refusal
/// cannot leave the VST3 binding awaiting an acknowledgement. Manual capture
/// also verifies the detached restore and live readback before staging an edit.
pub(super) fn capture(
    rack: &mut Rack,
    binding: &mut Binding,
    checkpoint: bool,
) -> Result<(Vec<u8>, Option<Gesture>), String> {
    let bytes = rack.archive()?;
    if !(1..=ARCHIVE_LIMIT as usize).contains(&bytes.len()) {
        return Err("Invalid ARA document archive.".into());
    }
    if !checkpoint || !binding.enabled {
        return Ok((bytes, None));
    }
    match binding.gesture(rack, 0, Some(SaveMode::Manual)) {
        CaptureResult::Changed(edit) => Ok((bytes, Some(edit))),
        CaptureResult::Unreadable(reason) => Err(reason),
        _ => Err("Wait for the pending ARA companion edit.".into()),
    }
}

impl Worker {
    pub(in super::super) fn launch_ara(
        generation: u64,
        rate: u32,
        device: &Device,
        store: Store,
        offline: bool,
        snapshot: &media::Snapshot,
        clip: Clip,
        archive: Option<Vec<u8>>,
        cancelled: &AtomicBool,
    ) -> Result<Self, String> {
        let devices = std::slice::from_ref(device);
        #[cfg(target_os = "macos")]
        let (source, transfer) = snapshot.grant()?;
        let (mut worker, mapping_bytes) = Self::spawn(
            generation,
            devices,
            store,
            offline,
            #[cfg(target_os = "macos")]
            Some(source),
        )?;
        // From spawn onward Worker::drop owns termination and reaping on
        // every error, including failed duplication and cancellation.
        #[cfg(windows)]
        let transfer = snapshot.handoff(worker.child())?;
        #[cfg(target_os = "macos")]
        let transfer = transfer.for_child(worker.child());
        if cancelled.load(Ordering::Acquire) {
            return Err("ARA launch cancelled.".into());
        }
        let grant = Grant {
            clip,
            transfer,
            size: archive.as_ref().map_or(0, |bytes| bytes.len() as u32),
            archive,
        };
        worker.send(
            Call::Start {
                mode: Mode::Ara(Box::new(grant)),
                initial: vec![],
                mapping_bytes,
                rate,
                offline,
                devices: devices.to_vec(),
            },
            LOAD,
        )?;
        Ok(worker)
    }

    pub(in super::super) fn ara_archive(
        &mut self,
        checkpoint: bool,
        device: &Device,
    ) -> Result<(Vec<u8>, Option<Gesture>), String> {
        let exchange = |w: &mut Self| -> Result<_, String> {
            if !w.ready_to_capture()? || !w.map.healthy() {
                return Err("ARA worker unavailable during capture.".into());
            }
            w.send(Call::Archive { checkpoint }, SAVE)?;
            let mut wire = w.receive()?;
            let result = wire
                .1
                .as_mut()
                .ok()
                .map(|r| (r.ara.take(), r.gesture.take()));
            let accepted = w.accept(wire)?;
            if !w.map.healthy() {
                return Err("ARA worker stopped during capture.".into());
            }
            match (accepted, result) {
                (true, Some((Some(Reply::Saved { bytes, .. }), edit))) => {
                    let previous = device
                        .state
                        .as_ref()
                        .or_else(|| w.infos[0].initial.as_ref().map(|c| &c.reference));
                    if edit.as_ref().is_some_and(|g| {
                        g.index != 0
                            || g.instance != device.instance
                            || g.before != device.state
                            || !device.state_matches(&g.after)
                            || (previous.is_some_and(|s| s.controller.is_some())
                                && g.after.controller.is_none())
                            || g.state.is_none()
                    }) {
                        return Err("Mismatched ARA companion checkpoint.".into());
                    }
                    Ok(Ok((bytes, edit)))
                }
                (false, Some((Some(Reply::Refused(reason)), None))) => Ok(Err(reason)),
                _ => Err("Invalid ARA archive response.".into()),
            }
        };
        // A validated refusal is recoverable. Lost, late or malformed data
        // cannot be retried on this generation.
        exchange(self).inspect_err(|_| self.map.fail())?
    }

    pub(in super::super) fn finish_ara(
        &mut self,
        edit: Gesture,
        commit: bool,
    ) -> Result<(), String> {
        let finish = |w: &mut Self| {
            if w.deadline.is_some() {
                w.wait()?;
            }
            w.finish_capture(edit, commit)
        };
        finish(self).inspect_err(|_| self.map.fail())
    }
}

#[cfg(test)]
mod tests;

#[cfg(target_os = "macos")]
#[test]
fn macos_insert_handshake_refuses_document_grants() {
    let rack = serde_json::from_str::<Mode>(r#""Rack""#).unwrap();
    assert!(rack.check_startup(false).is_ok());
    assert!(rack.check_startup(true).is_err());
    assert!(serde_json::from_str::<Mode>(r#"{"Ara":{}}"#).is_err());
    assert!(check_call(false, false, &Call::Archive { checkpoint: false }).is_err());
}
