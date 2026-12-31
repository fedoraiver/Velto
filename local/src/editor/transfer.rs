//! One complete image per mailbox. Only the bounding rectangle of the pending
//! changes crosses into desktop scratch space, even if the reader skips frames.
use super::{Header, Mailbox};
use std::sync::atomic::Ordering::{Relaxed, Release};

/// Physical client pixels. The returned BGRA rows are tightly packed.
#[derive(Debug, PartialEq, Eq)]
pub struct Update {
    pub sequence: u64,
    pub origin: [usize; 2],
    pub size: [usize; 2],
}

#[derive(Clone, Copy)]
struct Region {
    left: usize,
    top: usize,
    right: usize,
    bottom: usize,
}

impl Region {
    fn full([width, height]: [u32; 2]) -> Self {
        Self {
            left: 0,
            top: 0,
            right: width as usize,
            bottom: height as usize,
        }
    }

    fn size(self) -> [usize; 2] {
        [self.right - self.left, self.bottom - self.top]
    }

    fn union(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    fn store(self, header: &Header) {
        let bounds = [self.left, self.top, self.right, self.bottom];
        for (field, value) in header.damage.iter().zip(bounds) {
            field.store(value as u16, Relaxed);
        }
    }

    // Never use a peer-supplied offset or extent without checking the local view.
    fn pending(header: &Header, full: Self) -> Self {
        let [left, top, right, bottom] = header.damage.each_ref().map(|n| n.load(Relaxed) as usize);
        if left < right && right <= full.right && top < bottom && bottom <= full.bottom {
            Self {
                left,
                top,
                right,
                bottom,
            }
        } else {
            full
        }
    }
}

/// Find the first and last differing rows, then check just the columns that
/// could still widen the rectangle. A full-width change skips the interior.
fn difference<'a>(
    previous: &[u8],
    row: usize,
    source: impl Fn(usize) -> &'a [u8],
) -> Option<Region> {
    let mut rows = previous
        .chunks_exact(row)
        .enumerate()
        .filter(|(y, old)| *old != source(*y));
    let (top, _) = rows.next()?;
    let bottom = rows.next_back().map_or(top, |(y, _)| y) + 1;
    let mut left = row / 4;
    let mut right = 0;
    for y in top..bottom {
        let old = previous[y * row..][..row].as_chunks::<4>().0;
        let new = source(y).as_chunks::<4>().0;
        if old[..left] != new[..left] {
            left = old.iter().zip(new).position(|(a, b)| a != b).unwrap();
        }
        if old[right..] != new[right..] {
            right = old.iter().zip(new).rposition(|(a, b)| a != b).unwrap() + 1;
        }
        if left == 0 && right == old.len() {
            break;
        }
    }
    Some(Region {
        left,
        top,
        right,
        bottom,
    })
}

/// # Safety
/// The disjoint source and destination must each provide at least `row` bytes
/// at their respective strides for every row. Source bytes must be initialized.
unsafe fn copy_rows(
    src: *const u8,
    pitch: usize,
    dst: *mut u8,
    stride: usize,
    row: usize,
    height: usize,
) {
    // SAFETY: only contiguous spans can be combined, excluding driver padding.
    unsafe {
        if pitch == row && stride == row {
            std::ptr::copy_nonoverlapping(src, dst, row * height);
        } else {
            for y in 0..height {
                std::ptr::copy_nonoverlapping(src.add(y * pitch), dst.add(y * stride), row);
            }
        }
    }
}

impl Mailbox {
    pub fn publish(&self, bgra: &[u8], pitch: usize) -> bool {
        let row = self.size[0] as usize * 4;
        let height = self.size[1] as usize;
        if pitch < row
            || pitch
                .checked_mul(height - 1)
                .and_then(|n| n.checked_add(row))
                .is_none_or(|n| n > bgra.len())
        {
            return false;
        }
        // SAFETY: all rows are within the initialized source slice.
        unsafe { self.publish_mapped(bgra.as_ptr(), pitch, || true).is_some() }
    }

    /// Return the number of bytes written, including zero for a fresh capture
    /// identical to the current image. Recheck the capture epoch after comparing.
    ///
    /// # Safety
    /// Each row must provide width * 4 initialized, immutable bytes at the given
    /// stride throughout this call. The source must not overlap the section.
    pub unsafe fn publish_mapped(
        &self,
        data: *const u8,
        pitch: usize,
        current: impl FnOnce() -> bool,
    ) -> Option<usize> {
        let full = Region::full(self.size);
        let row = full.right * 4;
        if self.section.desktop.is_some()
            || self.closed()
            || data.is_null()
            || !(row..=262144).contains(&pitch)
        {
            return None;
        }
        // SAFETY: each row is initialized by the caller, unlike driver padding.
        let source = |y: usize| unsafe { std::slice::from_raw_parts(data.add(y * pitch), row) };
        // An unavailable compositor can deliver transparent black. Reject it
        // before changing any part of the last valid frame.
        if (0..full.bottom).all(|y| source(y).iter().all(|&v| v == 0)) {
            return None;
        }
        let _lock = self.lock()?;
        let header = self.header();
        let sequence = self.sequence();
        let changed = if sequence == 0 {
            Some(full)
        } else {
            // SAFETY: the lock protects the complete, tightly packed previous image.
            let old = unsafe { std::slice::from_raw_parts(self.pixels(), row * full.bottom) };
            difference(old, row, source)
        };
        if !current() || self.closed() {
            return None;
        }
        let Some(changed) = changed else {
            return Some(0);
        };
        let [width, height] = changed.size();
        // SAFETY: the local comparison bounds both images and the source is disjoint.
        unsafe {
            copy_rows(
                data.add(changed.top * pitch + changed.left * 4),
                pitch,
                self.pixels().add(changed.top * row + changed.left * 4),
                row,
                width * 4,
                height,
            );
        }
        let pending = if header.base.load(Relaxed) == sequence {
            changed
        } else {
            Region::pending(header, full).union(changed)
        };
        pending.store(header);
        header
            .sequence
            .store(sequence.wrapping_add(1).max(1), Release);
        Some(width * height * 4)
    }

    /// Read from the last applied image, or pass zero to request a complete image.
    /// A missed lock leaves the pending rectangle intact for the next pass.
    pub fn read(&self, previous: u64, bytes: &mut Vec<u8>) -> Option<Update> {
        let len = self.section.desktop.as_ref()?.bytes;
        if self.closed() || self.sequence() == previous {
            return None;
        }
        // Keep allocation and color conversion outside the frame lock.
        bytes.reserve(len.saturating_sub(bytes.len()));
        let _lock = self.lock()?;
        let sequence = self.sequence();
        if sequence == 0 || sequence == previous {
            return None;
        }
        let header = self.header();
        let full = Region::full(self.size);
        let area = if previous != 0 && header.base.load(Relaxed) == previous {
            Region::pending(header, full)
        } else {
            full
        };
        let [width, height] = area.size();
        // SAFETY: the locked slot and reserved destination both hold a full
        // frame. The validated rectangle is packed without gaps before set_len.
        unsafe {
            let start = (area.top * full.right + area.left) * 4;
            copy_rows(
                self.pixels().add(start),
                full.right * 4,
                bytes.as_mut_ptr(),
                width * 4,
                width * 4,
                height,
            );
            bytes.set_len(width * height * 4);
        }
        header.base.store(sequence, Relaxed);
        Some(Update {
            sequence,
            origin: [area.left, area.top],
            size: area.size(),
        })
    }
}
