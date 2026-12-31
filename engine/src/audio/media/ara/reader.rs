use super::{FRAMES, HASH, INVALID, Info, Layout, check_cancelled, io_error};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    sync::atomic::{AtomicBool, Ordering},
};

/// All reads use explicit offsets, including retries after short reads.
/// Duplicated Windows file handles share a file position.
fn read_at(file: &File, mut offset: u64, mut out: &mut [u8]) -> Result<(), String> {
    while !out.is_empty() {
        #[cfg(windows)]
        let n = std::os::windows::fs::FileExt::seek_read(file, out, offset);
        #[cfg(unix)]
        let n = std::os::unix::fs::FileExt::read_at(file, out, offset);
        let n = n.map_err(io_error)?;
        if n == 0 {
            return Err("Truncated ARA source snapshot.".into());
        }
        offset += n as u64;
        out = &mut out[n..];
    }
    Ok(())
}

/// The native owner keeps this reader alive through document destruction.
/// Each non-real-time call verifies its own blocks before changing output.
pub(crate) struct Reader {
    file: File,
    layout: Layout,
    index: Vec<u8>,
    cancelled: AtomicBool,
}

impl Reader {
    pub(super) fn checked(file: File, expected: &Info, seal: [u8; HASH]) -> Result<Self, String> {
        let layout = expected.layout()?;
        if file.metadata().map_err(io_error)?.len() != layout.data_bytes + layout.index_bytes as u64
        {
            return Err(INVALID.into());
        }
        let mut index = Vec::new();
        index
            .try_reserve_exact(layout.index_bytes)
            .map_err(|e| e.to_string())?;
        index.resize(layout.index_bytes, 0);
        read_at(&file, layout.data_bytes, &mut index)?;
        if expected.seal(&index)? != seal {
            return Err(INVALID.into());
        }
        Ok(Self {
            file,
            layout,
            index,
            cancelled: AtomicBool::new(false),
        })
    }

    pub(crate) fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    pub(crate) fn read(
        &self,
        start_frame: i64,
        frame_count: i64,
        out: &mut [f32],
    ) -> Result<(), String> {
        check_cancelled(&self.cancelled)?;
        let start = usize::try_from(start_frame).map_err(|_| INVALID)?;
        let Layout {
            channels, frames, ..
        } = self.layout;
        if !(1..=4096).contains(&frame_count)
            || start >= frames
            || frame_count as usize > frames - start
            || out.len() != frame_count as usize * channels
        {
            return Err("Invalid ARA source read range or buffer length.".into());
        }

        // At most two blocks, even when the request straddles a boundary.
        let first = start / FRAMES;
        let last = (start + frame_count as usize - 1) / FRAMES;
        let base = first * FRAMES;
        let end = ((last + 1) * FRAMES).min(frames);
        let stride = channels * size_of::<f32>();
        let mut bytes = vec![0; (end - base) * stride];
        read_at(&self.file, base as u64 * stride as u64, &mut bytes)?;
        for (i, block) in bytes.chunks(FRAMES * stride).enumerate() {
            let at = (first + i + 1) * HASH;
            if Sha256::digest(block)[..] != self.index[at..at + HASH] {
                return Err("ARA source block fingerprint changed.".into());
            }
        }
        check_cancelled(&self.cancelled)?;
        let offset = (start - base) * stride;
        for (sample, word) in out.iter_mut().zip(bytes[offset..].chunks_exact(4)) {
            *sample = f32::from_le_bytes(word.try_into().unwrap());
        }
        Ok(())
    }
}

#[cfg(all(test, windows, target_arch = "x86_64"))]
#[test]
#[ignore = "Spawned only by the ARA source handoff test"]
fn ara_source_child() {
    use super::Transfer;
    use std::io;
    if std::env::var_os("VELTO_TEST_ARA_SOURCE").is_none() {
        return;
    }
    let (info, transfer): (Info, Transfer) = serde_json::from_reader(io::stdin()).unwrap();
    let copy = || serde_json::to_value(&transfer).unwrap();
    for key in ["process", "handle"] {
        let mut invalid = copy();
        invalid[key] = 0.into();
        assert!(Reader::open(serde_json::from_value(invalid).unwrap(), &info).is_err());
    }
    let mut stale = info.clone();
    stale.generation += 1;
    assert!(Reader::open(serde_json::from_value(copy()).unwrap(), &stale).is_err());
    let reader = Reader::open(transfer, &info).unwrap();
    assert!(reader.file.set_len(0).is_err());
    let mut frame = [f32::NAN; 2];
    reader.read(0, 1, &mut frame).unwrap();
    assert_eq!(frame.map(f32::to_bits), [(-0.0f32).to_bits(), 0]);
    println!("ARA read-only handoff verified");
}
