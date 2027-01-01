//! The control thread is the sole consumer and file owner. The input callback
//! only sees the second preallocated ring, independent of the monitor.
use super::{
    CaptureTiming, Digest, Finished, Session, Sha256, Window, Writer, access, cleanup, retain,
};
use crate::{
    audio::{capture::RecordingInput, export_format::FileSpec},
    model::ExportFormat,
};
use ringbuf::traits::{Consumer, Observer};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::sync::atomic::Ordering::Acquire;
use tempfile::NamedTempFile;

struct Wave {
    input: RecordingInput,
    output: Staging,
    spec: FileSpec,
    bytes: Vec<u8>,
}

fn layout(frames: u64) -> io::Result<FileSpec> {
    FileSpec::new(ExportFormat::Wav, 32, frames).map_err(io::Error::other)
}

pub(super) fn open(
    session: &mut Session,
    rate: u32,
    window: Window<'_>,
) -> io::Result<(Box<dyn Writer>, u64)> {
    let spec = layout(window.keep)?;
    let output = Staging::new(temporary(session, window.take_id)?, rate)?;
    let capture = session
        .capture
        .as_mut()
        .ok_or_else(|| io::Error::other("Input unavailable."))?;
    let (input, xruns) = capture.record((rate as usize).max(131072), window.skip + window.keep);
    Ok((
        Box::new(Wave {
            input,
            output,
            spec,
            bytes: Vec::new(),
        }),
        xruns,
    ))
}

impl Writer for Wave {
    fn timing(&mut self) -> CaptureTiming {
        *self.input.timing.read()
    }

    fn pending(&self) -> usize {
        self.input.frames.occupied_len()
    }

    fn dropped(&self) -> u64 {
        self.input.drops.load(Acquire)
    }

    fn consume(&mut self, skip: usize, mut keep: usize) -> io::Result<()> {
        self.input.frames.skip(skip);
        if keep == 0 {
            return Ok(());
        }
        // One bounded queue snapshot, with no unflushed writer that could
        // append a partial batch again on drop after a disk error.
        self.bytes.clear();
        self.bytes
            .try_reserve(keep * FRAME_BYTES)
            .map_err(io::Error::other)?;
        let mut block = [[0.; 2]; 1024];
        while keep != 0 {
            let count = keep.min(block.len());
            if self.input.frames.pop_slice(&mut block[..count]) != count {
                return Err(io::Error::other("The input queue ended unexpectedly."));
            }
            self.spec.write_block(&mut self.bytes, &block[..count])?;
            keep -= count;
        }
        self.output.append(&self.bytes)
    }

    fn checkpoint(&mut self, frames: u64, ready: bool) -> io::Result<()> {
        self.output.checkpoint(frames, ready)
    }

    fn discard(mut self: Box<Self>) -> io::Result<()> {
        cleanup::remove(self.output.temp.take().unwrap())
    }

    fn finish(self: Box<Self>, frames: u64) -> io::Result<Finished> {
        self.output.finish(frames)
    }
}

const FRAME_BYTES: usize = 2 * size_of::<f32>();

// Keep one exclusively created file at the existing recovery location.
// A process exit must not leave an unknown member in the package workspace.
pub(super) fn temporary(session: &Session, id: &str) -> io::Result<NamedTempFile> {
    let mut temp = tempfile::Builder::new()
        .prefix(&format!(".velto-{id}-"))
        .suffix(".wav")
        .tempfile_in(session.output_base().parent().unwrap())?;
    if let Err(e) = access::check_published(temp.as_file(), temp.path()) {
        temp.disable_cleanup(true);
        return Err(e);
    }
    Ok(temp)
}

struct Staging {
    temp: Option<NamedTempFile>,
    rate: u32,
    frames: u64,
    described: u64,
    synced: u64,
    payload: Sha256,
}

impl Drop for Staging {
    fn drop(&mut self) {
        // Explicit cancellation reports cleanup failures to the user.
        // Preserve checkpointed data if control unwinds unexpectedly.
        if let Some(file) = self.temp.take()
            && !(self.synced != 0 && std::thread::panicking())
        {
            let _ = cleanup::remove(file);
        }
    }
}

impl Staging {
    fn new(mut temp: NamedTempFile, rate: u32) -> io::Result<Self> {
        // Never let NamedTempFile unlink a path after an identity check.
        temp.disable_cleanup(true);
        // Never advertise the planned duration. The first completed batch
        // supplies the actual header, even for a very short recording.
        let header = layout(1)?.file_bytes() - FRAME_BYTES as u64;
        if let Err(error) = temp.seek(SeekFrom::Start(header)) {
            let _ = cleanup::remove(temp);
            return Err(error);
        }
        Ok(Self {
            temp: Some(temp),
            rate,
            frames: 0,
            described: 0,
            synced: 0,
            payload: Sha256::new(),
        })
    }

    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        if bytes.is_empty() || !bytes.len().is_multiple_of(FRAME_BYTES) {
            return Err(io::Error::other("Expected complete recording frames."));
        }
        let next = self.frames + (bytes.len() / FRAME_BYTES) as u64;
        let end = layout(next)?.file_bytes();
        if end > access::MAX_BYTES {
            return Err(io::Error::other(
                "Recording reached the package media size limit.",
            ));
        }
        let file = self.temp.as_mut().unwrap().as_file_mut();
        let start = end - bytes.len() as u64;
        let expected = if self.frames == 0 { 0 } else { start };
        if file.metadata()?.len() != expected {
            return Err(io::Error::other("Recording length changed during capture."));
        }
        if let Err(error) = file.write_all(bytes) {
            // A short disk write cannot extend the confirmed prefix.
            let position = file.stream_position()?;
            if (start..=end).contains(&position) && file.metadata()?.len() == position {
                file.set_len(start)?;
            }
            return Err(error);
        }
        self.payload.update(bytes);
        self.frames = next;
        Ok(())
    }

    fn checkpoint(&mut self, frames: u64, force: bool) -> io::Result<()> {
        if frames != self.frames {
            return Err(io::Error::other("Recording frame count changed."));
        }
        // Velto rejects trailing bytes outside the RIFF length. Update the
        // header on every completed batch, but bound durable flushes to the
        // first batch, each second of input and the end of the take.
        if frames == self.synced || (frames == self.described && !force) {
            return Ok(());
        }
        let sync = force || self.synced == 0 || frames - self.synced >= u64::from(self.rate);
        let spec = layout(frames)?;
        let temp = self.temp.as_mut().unwrap();
        if sync {
            access::check_published(temp.as_file(), temp.path())?;
        }
        let file = temp.as_file_mut();
        if file.metadata()?.len() != spec.file_bytes() {
            return Err(io::Error::other(
                "Recording length changed before checkpoint.",
            ));
        }
        if frames != self.described {
            let mut header = Vec::new();
            spec.header(&mut header, self.rate)?;
            file.rewind()?;
            file.write_all(&header)?;
            file.seek(SeekFrom::Start(spec.file_bytes()))?;
            self.described = frames;
        }
        if sync {
            file.sync_all()?;
            self.synced = frames;
        }
        Ok(())
    }

    fn verify(&mut self, frames: u64) -> io::Result<String> {
        self.checkpoint(frames, true)?;
        let temp = self.temp.as_mut().unwrap();
        access::check_published(temp.as_file(), temp.path())?;
        let spec = layout(frames)?;
        let file = temp.as_file_mut();
        let mut header = Vec::new();
        spec.header(&mut header, self.rate)?;
        let mut actual = vec![0; header.len()];
        file.rewind()?;
        file.read_exact(&mut actual)?;
        let mut digest = Sha256::new();
        let size = spec.file_bytes() - header.len() as u64;
        let mut whole = Sha256::new_with_prefix(&actual);
        let mut input = file.take(size + 1);
        let mut block = [0; 16384];
        loop {
            let n = input.read(&mut block)?;
            if n == 0 {
                break;
            }
            digest.update(&block[..n]);
            whole.update(&block[..n]);
        }
        if actual != header
            || input.limit() != 1
            || digest.finalize() != self.payload.clone().finalize()
        {
            return Err(io::Error::other(
                "Recording contents changed during capture.",
            ));
        }
        Ok(format!("{:x}", whole.finalize()))
    }

    fn finish(mut self, frames: u64) -> io::Result<Finished> {
        let result = self.verify(frames);
        let mut temp = self.temp.take().unwrap();
        let hash = result.or_else(|e| {
            let name = retain(&mut temp)?;
            Err(io::Error::other(format!(
                "{e} Unverified recording '{name}' retained next to the project package."
            )))
        })?;
        Ok(Finished { temp, hash })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    // Opaque byte markers exercise only the file and header bookkeeping.
    const MARKER: &[u8; FRAME_BYTES] = b"marker01";

    #[test]
    fn checkpoint_headers_bound_the_durable_prefix_and_finish_syncs_the_tail() {
        let dir = tempfile::tempdir().unwrap();
        let file = NamedTempFile::new_in(dir.path()).unwrap();
        let path = file.path().to_owned();
        let mut stage = Staging::new(file, 3).unwrap();
        assert_eq!(path.metadata().unwrap().len(), 0);
        let header = |frames| {
            let mut bytes = Vec::new();
            layout(frames).unwrap().header(&mut bytes, 3).unwrap();
            bytes
        };
        for (frames, durable) in [(1, 1), (2, 1), (3, 1), (4, 4), (5, 4)] {
            stage.append(MARKER).unwrap();
            stage.checkpoint(frames, false).unwrap();
            let snapshot = fs::read(&path).unwrap();
            assert_eq!(stage.synced, durable);
            assert!(snapshot.starts_with(&header(frames)));
            assert_eq!(snapshot.len() as u64, layout(frames).unwrap().file_bytes());
        }
        assert!(stage.append(b"short").is_err());
        let mut completed = stage.finish(5).unwrap();
        let name = retain(&mut completed.temp).unwrap();
        let expected = [header(5), MARKER.repeat(5)].concat();
        assert_eq!(completed.hash, format!("{:x}", Sha256::digest(&expected)));
        drop(completed);
        let bytes = fs::read(dir.path().join(name)).unwrap();
        assert_eq!(bytes, expected);
    }

    #[test]
    fn package_limit_rejects_an_oversized_batch_before_writing() {
        let dir = tempfile::tempdir().unwrap();
        let file = NamedTempFile::new_in(dir.path()).unwrap();
        let path = file.path().to_owned();
        let mut stage = Staging::new(file, 48000).unwrap();
        let header = layout(1).unwrap().file_bytes() - FRAME_BYTES as u64;
        stage.frames = (access::MAX_BYTES - header) / FRAME_BYTES as u64;
        let error = stage.append(MARKER).unwrap_err();
        assert!(error.to_string().contains("package media size limit"));
        assert_eq!(path.metadata().unwrap().len(), 0);
    }

    #[test]
    fn changed_length_or_payload_never_becomes_a_verified_recording() {
        for truncate in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let file = NamedTempFile::new_in(dir.path()).unwrap();
            let path = file.path().to_owned();
            let mut stage = Staging::new(file, 48000).unwrap();
            stage.append(MARKER).unwrap();
            stage.checkpoint(1, false).unwrap();
            let mut other = fs::File::options().write(true).open(&path).unwrap();
            if truncate {
                other.set_len(1).unwrap();
            } else {
                other.seek(SeekFrom::End(-1)).unwrap();
                other.write_all(b"x").unwrap();
            }
            drop(other);
            let before = fs::read(&path).unwrap();
            let error = stage.finish(1).unwrap_err();
            assert!(error.to_string().contains("Unverified recording"));
            assert_eq!(fs::read(&path).unwrap(), before);
        }
    }

    #[test]
    fn cancellation_and_finalization_never_adopt_or_remove_a_replacement() {
        for cancel in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let file = NamedTempFile::new_in(dir.path()).unwrap();
            let path = file.path().to_owned();
            let mut stage = Staging::new(file, 48000).unwrap();
            stage.append(MARKER).unwrap();
            stage.checkpoint(1, false).unwrap();
            fs::rename(&path, dir.path().join("moved")).unwrap();
            fs::write(&path, b"unrelated").unwrap();
            if cancel {
                drop(stage);
            } else {
                assert!(stage.finish(1).is_err());
            }
            assert_eq!(fs::read(&path).unwrap(), b"unrelated");
        }
    }
}
