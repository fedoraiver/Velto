//! Private desktop/worker mailbox. One full BGRA image, no frame backlog.
//! The capture thread and the desktop never wait for one another.
use std::{
    ptr::NonNull,
    sync::atomic::{AtomicU16, AtomicU32, AtomicU64, AtomicUsize, Ordering::*},
};
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos::Mapping as OwnedHandle;
#[cfg(windows)]
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
#[cfg(windows)]
use windows_sys::Win32::{Foundation::*, Security::Cryptography::*, System::Memory::*};

pub mod shared;
mod transfer;
pub use transfer::Update;

const LIMIT: usize = 256 * 1024 * 1024;
static RESERVED: AtomicUsize = AtomicUsize::new(0);
pub const CAPACITY: usize = 128;
#[cfg(windows)]
const MAGIC: u32 = 0x5654_5805;
#[cfg(not(windows))]
const MAGIC: u32 = 0x5654_5803;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Input {
    pub kind: u8,
    pub modifiers: u8,
    pub code: u16,
    pub x: i16,
    pub y: i16,
}

impl Input {
    pub const MOVE: u8 = 1;
    pub const DOWN: u8 = 2;
    pub const UP: u8 = 3;
    pub const DOUBLE: u8 = 4;
    pub const WHEEL: u8 = 5;
    pub const HORIZONTAL: u8 = 6;
    pub const KEY_DOWN: u8 = 7;
    pub const KEY_UP: u8 = 8;
    pub const CHAR: u8 = 9;
    pub const LEAVE: u8 = 10;
    pub const MODIFIERS: u8 = 11;
    pub const SHIFT: u8 = 1;
    pub const CTRL: u8 = 2;
    pub const ALT: u8 = 4;
    #[cfg(target_os = "macos")]
    pub const COMMAND: u8 = 8;

    fn encode(self) -> u64 {
        u64::from(self.kind)
            | u64::from(self.modifiers) << 8
            | u64::from(self.code) << 16
            | u64::from(self.x as u16) << 32
            | u64::from(self.y as u16) << 48
    }

    fn decode(word: u64) -> Self {
        Self {
            kind: word as u8,
            modifiers: (word >> 8) as u8,
            code: (word >> 16) as u16,
            x: (word >> 32) as i16,
            y: (word >> 48) as i16,
        }
    }
}

#[repr(C, align(64))]
struct Header {
    magic: AtomicU32,
    desktop: AtomicU32,
    worker: AtomicU32,
    width: AtomicU32,
    height: AtomicU32,
    closed: AtomicU32,
    frame_lock: AtomicU32,
    head: AtomicU32,
    tail: AtomicU32,
    reset: AtomicU32,
    sequence: AtomicU64,
    // Under frame_lock, damage covers all changes since the desktop read base.
    base: AtomicU64,
    damage: [AtomicU16; 4],
    input: [AtomicU64; CAPACITY],
    shared: shared::Control,
}

// Keep the CPU controls and input ring at their original offsets.
const _: () = assert!(size_of::<Header>() == 128 + CAPACITY * 8);

struct Reservation<'a> {
    reserved: &'a AtomicUsize,
    bytes: usize,
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        self.reserved.fetch_sub(self.bytes, Relaxed);
    }
}

struct Section<'a, H> {
    // Field order closes the handle before returning the desktop's bytes.
    handle: H,
    desktop: Option<Reservation<'a>>,
}

impl<'a, H> Section<'a, H> {
    fn open(
        budget: Option<&'a AtomicUsize>,
        bytes: usize,
        open: impl FnOnce() -> Option<H>,
    ) -> Option<Self> {
        let desktop = if let Some(reserved) = budget {
            reserved
                .try_update(Relaxed, Relaxed, |used| {
                    used.checked_add(bytes).filter(|&total| total <= LIMIT)
                })
                .ok()?;
            Some(Reservation { reserved, bytes })
        } else {
            None
        };
        Some(Self {
            handle: open()?,
            desktop,
        })
    }
}

/// A section is created before its random name goes through the authenticated
/// placement path. The worker can claim it only once. No OS handle crosses IPC.
pub struct Mailbox {
    ptr: NonNull<Header>,
    section: Section<'static, OwnedHandle>,
    size: [u32; 2],
}

// SAFETY: the mapped region lives as long as this object. All shared controls
// are aligned atomics. Exclusive pixel access is guarded by frame_lock.
unsafe impl Send for Mailbox {}
unsafe impl Sync for Mailbox {}

struct FrameLock<'a>(&'a AtomicU32);
impl Drop for FrameLock<'_> {
    fn drop(&mut self) {
        self.0.store(0, Release);
    }
}

impl Mailbox {
    pub fn create(size: [u32; 2]) -> Option<([u8; 16], Self)> {
        let mut nonce = [0u8; 16];
        #[cfg(target_os = "macos")]
        macos::random(&mut nonce)?;
        // SAFETY: use the system RNG with a writable fixed buffer.
        #[cfg(windows)]
        if unsafe {
            BCryptGenRandom(
                std::ptr::null_mut(),
                nonce.as_mut_ptr(),
                16,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            )
        } != 0
        {
            return None;
        }
        Some((nonce, Self::map(nonce, size, std::process::id(), true)?))
    }

    pub fn connect(nonce: [u8; 16], size: [u32; 2], desktop: u32) -> Option<Self> {
        Self::map(nonce, size, desktop, false)
    }

    fn map(nonce: [u8; 16], size: [u32; 2], pid: u32, desktop: bool) -> Option<Self> {
        if pid == 0 || nonce == [0; 16] || size.iter().any(|v| !(1..=16_384).contains(v)) {
            return None;
        }
        let bytes = size[0] as usize * size[1] as usize * 4;
        if bytes > 64 * 1024 * 1024 {
            return None;
        }
        let len = size_of::<Header>() + bytes;
        #[cfg(target_os = "macos")]
        let section = Section::open(desktop.then_some(&RESERVED), bytes, || {
            macos::Mapping::open(nonce, len, desktop)
        })?;
        #[cfg(target_os = "macos")]
        let ptr = section.handle.ptr;
        #[cfg(windows)]
        let (section, ptr) = {
            let name: Vec<_> = format!(
                "Local\\VeltoFrame_{pid}_{:032x}\0",
                u128::from_le_bytes(nonce)
            )
            .encode_utf16()
            .collect();
            // SAFETY: the name is terminated. Each successful call returns one
            // owned handle, including the rejected name-collision case.
            let section = Section::open(desktop.then_some(&RESERVED), bytes, || unsafe {
                let raw = if desktop {
                    let handle = CreateFileMappingW(
                        INVALID_HANDLE_VALUE,
                        std::ptr::null(),
                        PAGE_READWRITE,
                        0,
                        len as u32,
                        name.as_ptr(),
                    );
                    if !handle.is_null() && GetLastError() == ERROR_ALREADY_EXISTS {
                        CloseHandle(handle);
                        return None;
                    }
                    handle
                } else {
                    OpenFileMappingW(FILE_MAP_WRITE, 0, name.as_ptr())
                };
                if raw.is_null() {
                    return None;
                }
                Some(OwnedHandle::from_raw_handle(raw))
            })?;
            // SAFETY: the view has a checked length, aligned header and one
            // fixed-size byte range. Only local dimensions determine its length.
            let view =
                unsafe { MapViewOfFile(section.handle.as_raw_handle(), FILE_MAP_WRITE, 0, 0, len) };
            (section, NonNull::new(view.Value.cast::<Header>())?)
        };
        let result = Self { ptr, section, size };
        let h = result.header();
        if desktop {
            h.desktop.store(pid, Relaxed);
            h.width.store(size[0], Relaxed);
            h.height.store(size[1], Relaxed);
            h.magic.store(MAGIC, Release);
        } else if h.magic.load(Acquire) != MAGIC
            || h.desktop.load(Relaxed) != pid
            || h.width.load(Relaxed) != size[0]
            || h.height.load(Relaxed) != size[1]
            || result.closed()
            || h.worker
                .compare_exchange(0, std::process::id(), AcqRel, Relaxed)
                .is_err()
        {
            return None;
        }
        #[cfg(target_os = "macos")]
        if !desktop {
            result.section.handle.unlink()?;
        }
        Some(result)
    }

    fn header(&self) -> &Header {
        // SAFETY: mapped for at least size_of::<Header>() through drop.
        unsafe { self.ptr.as_ref() }
    }

    fn pixels(&self) -> *mut u8 {
        // SAFETY: the fixed pixel region follows the aligned header.
        unsafe { self.ptr.as_ptr().add(1).cast() }
    }

    pub fn closed(&self) -> bool {
        self.header().closed.load(Acquire) != 0
    }
    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    fn lock(&self) -> Option<FrameLock<'_>> {
        let lock = &self.header().frame_lock;
        lock.compare_exchange(0, 1, Acquire, Relaxed).ok()?;
        Some(FrameLock(lock))
    }

    /// The first valid frame and each subsequent pixel change advance this value.
    pub fn sequence(&self) -> u64 {
        self.header().sequence.load(Acquire)
    }

    /// A cancelled gesture invalidates the entire pending batch. Subsequent
    /// events must wait for the worker's cancellation acknowledgement.
    pub fn cancel(&self) {
        self.header().reset.store(1, Release);
    }

    pub fn send(&self, event: Input) -> bool {
        #[cfg(windows)]
        if self.native_requested() {
            return false;
        }
        let h = self.header();
        if self.section.desktop.is_none() || self.closed() || h.reset.load(Acquire) != 0 {
            return false;
        }
        let head = h.head.load(Relaxed);
        if head.wrapping_sub(h.tail.load(Acquire)) >= CAPACITY as u32 {
            self.cancel();
            return false;
        }
        h.input[head as usize % CAPACITY].store(event.encode(), Relaxed);
        h.head.store(head.wrapping_add(1), Release);
        true
    }

    pub fn drain(&self, mut apply: impl FnMut(Option<Input>)) {
        if self.section.desktop.is_some() {
            return;
        }
        let h = self.header();
        for _ in 0..CAPACITY {
            let head = h.head.load(Acquire);
            let tail = h.tail.load(Relaxed);
            if self.closed()
                || h.reset.load(Acquire) != 0
                || head.wrapping_sub(tail) > CAPACITY as u32
            {
                h.tail.store(h.head.load(Acquire), Release);
                h.reset.store(0, Release);
                apply(None);
                return;
            }
            if head == tail {
                return;
            }
            let input = h.input[tail as usize % CAPACITY].load(Relaxed);
            h.tail.store(tail.wrapping_add(1), Release);
            apply(Some(Input::decode(input)));
        }
    }
}

impl Drop for Mailbox {
    fn drop(&mut self) {
        if self.section.desktop.is_some() {
            self.header().closed.store(1, Release);
        }
        // SAFETY: no outstanding accesses through this local view remain.
        #[cfg(windows)]
        unsafe {
            UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                Value: self.ptr.as_ptr().cast(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SIZE: [u32; 2] = [3, 2];

    fn pair() -> (Mailbox, Mailbox) {
        let (nonce, ui) = Mailbox::create(SIZE).unwrap();
        let worker = Mailbox::connect(nonce, SIZE, std::process::id()).unwrap();
        (ui, worker)
    }

    #[test]
    fn texture_lifetime_reserves_before_open_and_refunds_after_handle_close() {
        struct Handle<'a>(&'a AtomicUsize);
        impl Drop for Handle<'_> {
            fn drop(&mut self) {
                assert_eq!(self.0.load(Relaxed), LIMIT);
            }
        }

        let used = AtomicUsize::new(0);
        let frame = 64 * 1024 * 1024;
        let slots: Vec<_> = (0..3)
            .map(|_| Section::open(Some(&used), frame, || Some(())).unwrap())
            .collect();
        for _ in 0..64 {
            let last = Section::open(Some(&used), frame, || {
                assert_eq!(used.load(Relaxed), LIMIT);
                Some(Handle(&used))
            })
            .unwrap();
            assert!(Section::<()>::open(Some(&used), 4, || panic!("Over budget")).is_none());
            let peer = Section::open(None, frame, || Some(())).unwrap();
            assert!(peer.desktop.is_none());
            drop(last);
            assert_eq!(used.load(Relaxed), LIMIT - frame);
            drop(peer);
            assert_eq!(used.load(Relaxed), LIMIT - frame);
        }
        drop(slots);
        assert_eq!(used.load(Relaxed), 0);
    }

    #[test]
    fn texture_lifetime_failed_open_and_failed_view_refund_only_their_own_bytes() {
        let used = AtomicUsize::new(0);
        let live = Section::open(Some(&used), 16, || Some(())).unwrap();
        for _ in 0..64 {
            assert!(Section::<()>::open(Some(&used), 32, || None).is_none());
            assert_eq!(used.load(Relaxed), 16);
            let failed_view = || -> Option<()> {
                let _section = Section::open(Some(&used), 48, || Some(()))?;
                assert_eq!(used.load(Relaxed), 64);
                None
            };
            assert!(failed_view().is_none());
            assert_eq!(used.load(Relaxed), 16);
        }
        drop(live);
        assert_eq!(used.load(Relaxed), 0);
    }

    #[test]
    fn texture_section_is_per_view_and_has_one_owner() {
        assert!(Mailbox::create([0, 1]).is_none());
        assert!(Mailbox::create([8192, 4096]).is_none());
        let (nonce, ui) = Mailbox::create(SIZE).unwrap();
        let pid = std::process::id();
        assert!(Mailbox::connect(nonce, [2, 3], pid).is_none());
        assert!(Mailbox::connect(nonce, SIZE, pid + 1).is_none());
        let worker = Mailbox::connect(nonce, SIZE, pid).unwrap();
        assert!(Mailbox::connect(nonce, SIZE, pid).is_none());
        drop(ui);
        assert!(worker.closed());
        assert!(!worker.publish(&[0; 24], 12));
    }

    #[test]
    fn texture_latest_padded_rows_do_not_publish_invalid_frames_or_wait_for_reader() {
        let (ui, worker) = pair();
        let mut buf = vec![];
        assert!(ui.read(0, &mut buf).is_none());
        let mut transparent = [0; 32];
        transparent[12..16].fill(255);
        assert!(!worker.publish(&transparent, 16));
        assert_eq!(worker.sequence(), 0);
        assert!(!worker.publish(&[7; 32], 11));
        assert!(!worker.publish(&[7; 27], 16));
        assert!(!worker.publish(&[7; 32], usize::MAX));
        let lock = ui.lock().unwrap();
        assert!(!worker.publish(&[7; 32], 16));
        drop(lock);
        for n in 0..100 {
            let mut data = [0xFE; 32];
            data[..12].fill(n);
            data[16..28].fill(n + 1);
            assert!(worker.publish(&data, 16));
        }
        assert_eq!(ui.read(0, &mut buf).unwrap().sequence, 100);
        assert_eq!(buf, [[99; 12], [100; 12]].concat());
        assert!(ui.read(100, &mut buf).is_none());
    }

    #[test]
    fn texture_transfer_counts_padding_duplicates_and_coalesced_edits() {
        let (ui, worker) = pair();
        let mut bytes = Vec::new();
        let mut frame = [17u8; 28];
        let write = |frame: &[u8; 28]| {
            // SAFETY: two 12-byte rows at stride 16, with no trailing padding.
            unsafe { worker.publish_mapped(frame.as_ptr(), 16, || true).unwrap() }
        };
        let mut written = write(&frame);
        let first = ui.read(0, &mut bytes).unwrap();
        assert_eq!(
            (first.origin, first.size, bytes.len()),
            ([0, 0], [3, 2], 24)
        );
        let mut read = bytes.len();
        for padding in 0..64 {
            frame[12..16].fill(padding);
            written += write(&frame);
            assert!(ui.read(first.sequence, &mut bytes).is_none());
        }
        frame[4..8].fill(33);
        written += write(&frame);
        let lock = worker.lock().unwrap();
        assert!(ui.read(first.sequence, &mut bytes).is_none());
        drop(lock);
        frame[24..28].fill(42);
        written += write(&frame);
        assert_eq!(write(&frame), 0);
        let next = ui.read(first.sequence, &mut bytes).unwrap();
        assert_eq!(next.sequence, first.sequence + 2);
        assert_eq!((next.origin, next.size), ([1, 0], [2, 2]));
        assert_eq!(bytes, [[33; 4], [17; 4], [17; 4], [42; 4]].concat());
        read += bytes.len();
        // Previously all 68 captures wrote a full slot. The desktop read a
        // full slot for the first, every padded duplicate and the last frame.
        assert_eq!((written, read), (24 + 2 * 4, 24 + 16));
        assert!(written < 68 * 24 && read < 66 * 24);
    }

    #[test]
    fn texture_transfer_cancel_and_rejection_preserve_the_pending_image() {
        let (ui, worker) = pair();
        let mut bytes = Vec::new();
        let mut frame = [11; 24];
        assert!(worker.publish(&frame, 12));
        let first = ui.read(0, &mut bytes).unwrap();
        frame[23] = 12;
        assert!(worker.publish(&frame, 12));
        // SAFETY: a complete packed image, cancelled after comparison.
        unsafe {
            assert_eq!(worker.publish_mapped([99; 24].as_ptr(), 12, || false), None);
        }
        assert!(!worker.publish(&[0; 24], 12));
        let update = ui.read(first.sequence, &mut bytes).unwrap();
        assert_eq!(update.sequence, first.sequence + 1);
        assert_eq!((update.origin, update.size), ([2, 1], [1, 1]));
        assert_eq!(bytes, [11, 11, 11, 12]);
        assert!(worker.publish(&frame, 12));
        assert!(ui.read(update.sequence, &mut bytes).is_none());
        assert_eq!(ui.read(0, &mut bytes).unwrap().size, [3, 2]);
        assert_eq!(bytes, frame);
    }

    #[test]
    fn texture_transfer_stale_base_or_invalid_damage_reads_the_local_bounds() {
        let (ui, worker) = pair();
        let mut bytes = Vec::new();
        let mut frame = [7; 24];
        assert!(worker.publish(&frame, 12));
        let first = ui.read(0, &mut bytes).unwrap();
        frame[4] = 8;
        assert!(worker.publish(&frame, 12));
        let next = ui.read(first.sequence, &mut bytes).unwrap();
        assert_eq!(next.size, [1, 1]);
        frame[8] = 9;
        assert!(worker.publish(&frame, 12));
        let recovered = ui.read(first.sequence, &mut bytes).unwrap();
        assert_eq!(recovered.size, [3, 2]);
        assert_eq!(bytes, frame);
        frame[0] = 10;
        assert!(worker.publish(&frame, 12));
        worker.header().damage[2].store(u16::MAX, Relaxed);
        let fixed = ui.read(recovered.sequence, &mut bytes).unwrap();
        assert_eq!((fixed.origin, fixed.size), ([0, 0], [3, 2]));
        assert_eq!(bytes, frame);
    }

    #[test]
    fn texture_input_overflow_cancels_a_drag_and_recovers_without_replaying_any_press() {
        let (ui, worker) = pair();
        let input = Input {
            kind: Input::MOVE,
            modifiers: Input::SHIFT | Input::CTRL,
            code: 0,
            x: -8,
            y: 123,
        };
        for _ in 0..CAPACITY {
            assert!(ui.send(input))
        }
        assert!(!ui.send(Input {
            kind: Input::UP,
            ..input
        }));
        assert!(!ui.send(input));
        let mut events = vec![];
        worker.drain(|e| events.push(e));
        assert_eq!(events, [None]);
        assert!(ui.send(input));
        worker.drain(|e| events.push(e));
        assert_eq!(events, [None, Some(input)]);
        assert!(!worker.send(input));
        assert!(!ui.publish(&[0; 24], 12));
    }
}
