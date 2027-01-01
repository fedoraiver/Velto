//! One short-lived name per desktop image. The verified placement carries
//! the full nonce. Neither an object pointer nor a file path crosses IPC.
use super::Header;
use std::{
    ffi::CString,
    fs::File,
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::fs::MetadataExt,
    },
    ptr::NonNull,
};

pub(super) fn random(nonce: &mut [u8; 16]) -> Option<()> {
    // SAFETY: Darwin fills the supplied writable buffer or returns an error.
    unsafe { (libc::getentropy(nonce.as_mut_ptr().cast(), nonce.len()) == 0).then_some(()) }
}

fn name(nonce: [u8; 16]) -> CString {
    // Darwin permits 31 bytes. Encode all 128 bits in 26 base32 digits.
    let mut value = u128::from_le_bytes(nonce);
    let mut bytes = b"/ve".to_vec();
    for _ in 0..26 {
        bytes.push(b"0123456789abcdefghijklmnopqrstuv"[(value & 31) as usize]);
        value >>= 5;
    }
    CString::new(bytes).unwrap()
}

struct Name(CString);
impl Drop for Name {
    fn drop(&mut self) {
        // SAFETY: only the exclusive creator owns cleanup on a failed open
        // or an unclaimed view. A successful claim already removed the name.
        unsafe {
            libc::shm_unlink(self.0.as_ptr());
        }
    }
}

pub(super) struct Mapping {
    pub(super) ptr: NonNull<Header>,
    len: usize,
    name: CString,
    _cleanup: Option<Name>,
}

impl Mapping {
    pub(super) fn open(nonce: [u8; 16], len: usize, desktop: bool) -> Option<Self> {
        let name = name(nonce);
        let flags = if desktop {
            libc::O_CREAT | libc::O_EXCL
        } else {
            0
        };
        // SAFETY: only the successful opener adopts this new descriptor.
        let file = unsafe {
            let fd = libc::shm_open(name.as_ptr(), flags | libc::O_RDWR, 0o600);
            if fd < 0 {
                return None;
            }
            File::from_raw_fd(fd)
        };
        let cleanup = desktop.then(|| Name(name.clone()));
        if desktop {
            file.set_len(len as u64).ok()?;
        }
        let meta = file.metadata().ok()?;
        // SAFETY: no pointer arguments. Darwin can round up to a whole page.
        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        if page <= 0
            || meta.uid() != unsafe { libc::geteuid() }
            || meta.mode() & 0o077 != 0
            || (meta.len() != len as u64
                && meta.len() != len.next_multiple_of(page as usize) as u64)
        {
            return None;
        }
        // SAFETY: the local length covers a page-aligned header and bounded
        // pixels. POSIX zeroes fresh bytes. Closing the fd keeps the map live.
        let raw = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                file.as_raw_fd(),
                0,
            )
        };
        if raw == libc::MAP_FAILED {
            return None;
        }
        let Some(ptr) = NonNull::new(raw.cast()) else {
            unsafe {
                libc::munmap(raw, len);
            }
            return None;
        };
        Some(Self {
            ptr,
            len,
            name,
            _cleanup: cleanup,
        })
    }

    pub(super) fn unlink(&self) -> Option<()> {
        // SAFETY: called only after a successful header and single-owner check.
        unsafe { (libc::shm_unlink(self.name.as_ptr()) == 0).then_some(()) }
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: the last local owner is dropping its original view.
        unsafe {
            libc::munmap(self.ptr.as_ptr().cast(), self.len);
        }
    }
}
