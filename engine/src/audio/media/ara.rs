//! Pin one approved load on the control thread. A non-real-time task makes
//! an independent, pathless copy before the worker starts. No callback needs
//! the session, the playback cursor or a round trip over the control pipe.
use super::{Loaded, Pool, SNAPSHOT_BYTES, SNAPSHOT_FILES, storage::FRAMES};
use crate::model::media::Source as Declaration;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{self, Write},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

#[cfg(any(
    test,
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
mod reader;
#[cfg(any(
    test,
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
pub(crate) use reader::Reader;
#[cfg(all(windows, target_arch = "x86_64"))]
mod windows;
#[cfg(all(windows, target_arch = "x86_64"))]
pub(crate) use windows::Transfer;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod macos;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub(crate) use macos::{Inheritance, Transfer};
#[cfg(test)]
mod tests;

const INVALID: &str = "Invalid or stale ARA source snapshot.";
const LIMIT: &str = "ARA source snapshots exceed 8 GiB or 256 files.";
const HASH: usize = 32;

/// Media identity is independent of the ARA modification and clip instance.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Info {
    pub media_id: String,
    pub fingerprint: String,
    pub generation: u64,
    pub source_rate: f64,
    pub source_frames: i64,
    pub channels: u32,
}

#[derive(Clone)]
pub(crate) struct Source {
    loaded: Arc<Loaded>,
    info: Info,
}

impl Pool {
    pub(crate) fn ara_source(&self, source: &Declaration) -> Result<Source, String> {
        let loaded = self
            .current
            .0
            .get(&source.id)
            .filter(|load| load.matches(source))
            .ok_or("Prepare the current media source before binding ARA.")?;
        let info = Info {
            media_id: source.id.clone(),
            fingerprint: loaded.fingerprint.clone(),
            generation: self.generation(),
            source_rate: f64::from(loaded.native.sample_rate.ok_or(INVALID)?),
            source_frames: i64::try_from(loaded.native.frames.ok_or(INVALID)?)
                .map_err(|_| INVALID)?,
            channels: u32::try_from(loaded.channels).map_err(|_| INVALID)?,
        };
        info.layout()?;
        Ok(Source {
            loaded: loaded.clone(),
            info,
        })
    }
}

// Interleaved little-endian f32 blocks followed by a random per-copy marker
// and one SHA-256 per block. Derive every offset from the expected metadata,
// never from a length, page count or offset supplied by the worker.
struct Layout {
    frames: usize,
    channels: usize,
    data_bytes: u64,
    index_bytes: usize,
}

impl Info {
    fn layout(&self) -> Result<Layout, String> {
        if !crate::model::identifier(&self.media_id)
            || self.fingerprint.len() != 64
            || !self.fingerprint.bytes().all(|b| b.is_ascii_hexdigit())
            || !(1.0..=768000.0).contains(&self.source_rate)
            || self.source_rate.fract() != 0.
            || self.source_frames <= 0
            || !matches!(self.channels, 1 | 2)
        {
            return Err(INVALID.into());
        }
        let frames = usize::try_from(self.source_frames).map_err(|_| LIMIT)?;
        let channels = self.channels as usize;
        let data_bytes = (frames as u64)
            .checked_mul((channels * size_of::<f32>()) as u64)
            .filter(|&len| len <= SNAPSHOT_BYTES)
            .ok_or(LIMIT)?;
        let index_bytes = (1 + frames.div_ceil(FRAMES)) * HASH;
        if data_bytes + index_bytes as u64 > SNAPSHOT_BYTES {
            return Err(LIMIT.into());
        }
        Ok(Layout {
            frames,
            channels,
            data_bytes,
            index_bytes,
        })
    }

    fn seal(&self, index: &[u8]) -> Result<[u8; HASH], String> {
        let mut hash = Sha256::new();
        hash.update(b"Velto ARA source v1");
        hash.update(serde_json::to_vec(self).map_err(|e| e.to_string())?);
        hash.update(index);
        Ok(hash.finalize().into())
    }
}

// Separate from AU02's retained loads. Outstanding preparations, running
// workers and workers retiring after a replacement all share this limit.
struct Usage {
    bytes: u64,
    files: usize,
}

static USAGE: Mutex<Usage> = Mutex::new(Usage { bytes: 0, files: 0 });

struct Reservation(u64);

impl Reservation {
    fn new(bytes: u64) -> Result<Self, String> {
        let mut usage = USAGE.lock().map_err(|_| LIMIT)?;
        if usage.files >= SNAPSHOT_FILES || bytes > SNAPSHOT_BYTES - usage.bytes {
            return Err(LIMIT.into());
        }
        usage.files += 1;
        usage.bytes += bytes;
        Ok(Self(bytes))
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        let mut usage = USAGE.lock().unwrap_or_else(|e| e.into_inner());
        usage.files -= 1;
        usage.bytes -= self.0;
    }
}

/// Retain in the engine until the child has exited, including failed starts.
pub(crate) struct Snapshot {
    file: File,
    seal: [u8; HASH],
    #[cfg(any(
        all(windows, target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64")
    ))]
    handed_off: AtomicBool,
    _reservation: Reservation,
}

fn check_cancelled(cancelled: &AtomicBool) -> Result<(), String> {
    if cancelled.load(Ordering::Acquire) {
        return Err("ARA source access cancelled.".into());
    }
    Ok(())
}

fn io_error(error: io::Error) -> String {
    format!("ARA source snapshot I/O failed. {error}")
}

impl Source {
    pub(crate) fn info(&self) -> &Info {
        &self.info
    }

    /// Recheck on the control thread before publishing a prepared worker.
    pub(crate) fn is_current(&self, pool: &Pool) -> bool {
        self.info.generation == pool.generation()
            && pool
                .current
                .0
                .get(&self.info.media_id)
                .is_some_and(|load| Arc::ptr_eq(load, &self.loaded))
    }

    pub(crate) fn snapshot(&self, cancelled: &AtomicBool) -> Result<Snapshot, String> {
        check_cancelled(cancelled)?;
        let layout = self.info.layout()?;
        let reservation = Reservation::new(layout.data_bytes + layout.index_bytes as u64)?;
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        let (mut file, read_only) = macos::private_file()?;
        #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
        let mut file = tempfile::tempfile().map_err(io_error)?;
        let mut index = Vec::new();
        index
            .try_reserve_exact(layout.index_bytes)
            .map_err(|e| e.to_string())?;
        index.extend_from_slice(&rand::random::<[u8; HASH]>());
        let mut reader = self.loaded.reader();
        let mut block = Vec::with_capacity(FRAMES * layout.channels * size_of::<f32>());
        for start in (0..layout.frames).step_by(FRAMES) {
            check_cancelled(cancelled)?;
            block.clear();
            let end = (start + FRAMES).min(layout.frames);
            for frame in reader.slice(start..end)? {
                for sample in &frame[..layout.channels] {
                    block.extend_from_slice(&sample.to_le_bytes());
                }
            }
            file.write_all(&block).map_err(io_error)?;
            index.extend_from_slice(&Sha256::digest(&block));
        }
        check_cancelled(cancelled)?;
        file.write_all(&index).map_err(io_error)?;
        file.flush().map_err(io_error)?;
        let seal = self.info.seal(&index)?;
        check_cancelled(cancelled)?;
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        let file = read_only;
        Ok(Snapshot {
            file,
            seal,
            #[cfg(any(
                all(windows, target_arch = "x86_64"),
                all(target_os = "macos", target_arch = "aarch64")
            ))]
            handed_off: AtomicBool::new(false),
            _reservation: reservation,
        })
    }
}
