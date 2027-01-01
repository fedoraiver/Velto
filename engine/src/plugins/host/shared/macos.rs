//! A one-use POSIX shared-memory capability. Remove the name before sizing
//! or publishing the rings. Only the new worker inherits a descriptor.
use super::{Acquire, Arc, Layout, Mapping, NonNull, Relaxed, Shared};
use std::{
    ffi::CString,
    fs::File,
    io,
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::process::CommandExt,
    },
    process::Command,
};

const DESCRIPTOR: &str = "VELTO_PLUGIN_MAPPING_FD";

fn create(size: u32) -> io::Result<File> {
    // Darwin limits POSIX shm names to 31 bytes. The name is never sent
    // to the worker and is independent of the private protocol nonce.
    let name = CString::new(format!("/v{:028x}", rand::random::<u128>() >> 16)).unwrap();
    // SAFETY: shm_open returns a fresh close-on-exec descriptor on macOS.
    // O_EXCL prevents attaching to or unlinking an existing allocation.
    let file = unsafe {
        let fd = libc::shm_open(
            name.as_ptr(),
            libc::O_CREAT | libc::O_EXCL | libc::O_RDWR,
            0o600,
        );
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let file = File::from_raw_fd(fd);
        if libc::shm_unlink(name.as_ptr()) != 0 {
            return Err(io::Error::last_os_error());
        }
        file
    };
    file.set_len(u64::from(size))?;
    Ok(file)
}

fn inherited() -> io::Result<File> {
    let fd = std::env::var(DESCRIPTOR)
        .ok()
        .and_then(|s| s.parse::<i32>().ok())
        .filter(|&fd| fd > libc::STDERR_FILENO)
        .ok_or_else(|| io::Error::other("Missing private plug-in mapping"))?;
    // SAFETY: only the child's post-exec bootstrap consumes this descriptor.
    // Check that it is live before adopting it, then forbid further inheritance.
    unsafe {
        if libc::fcntl(fd, libc::F_GETFD) != 0
            || libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) < 0
        {
            return Err(io::Error::other("Invalid inherited plug-in mapping"));
        }
        Ok(File::from_raw_fd(fd))
    }
}

impl Mapping {
    pub(in crate::plugins::host) fn inherit(&self, command: &mut Command) -> io::Result<()> {
        let file = self
            .section
            .as_ref()
            .ok_or_else(|| io::Error::other("Missing plug-in mapping"))?
            .try_clone()?;
        let fd = file.as_raw_fd();
        if fd <= libc::STDERR_FILENO {
            return Err(io::Error::other("Invalid plug-in descriptor"));
        }
        command.env(DESCRIPTOR, fd.to_string());
        // SAFETY: the command owns the duplicate. Only the forked child
        // clears CLOEXEC, with a single async-signal-safe operation.
        unsafe {
            command.pre_exec(move || {
                if libc::fcntl(file.as_raw_fd(), libc::F_SETFD, 0) == -1 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        Ok(())
    }

    pub(in crate::plugins::host) fn open(
        scope: &str,
        owner: bool,
        layout: Layout,
    ) -> Result<Arc<Self>, String> {
        let file = if owner {
            create(layout.bytes())
        } else {
            inherited()
        }
        .map_err(|e| format!("Cannot open private plug-in mapping: {e}"))?;
        Self::map_file(scope, owner, layout, file)
    }

    fn map_file(scope: &str, owner: bool, layout: Layout, file: File) -> Result<Arc<Self>, String> {
        let nonce = u128::from_str_radix(scope, 16)
            .ok()
            .filter(|_| scope.len() == 32 && scope.bytes().all(|c| c.is_ascii_hexdigit()))
            .ok_or("Invalid plug-in mapping scope")?;
        let size = layout.bytes() as usize;
        // Darwin reports the allocation rounded up to the host page size.
        // The frame and the two published strides still bind the exact size.
        let actual = file.metadata().map_err(|e| e.to_string())?.len();
        // SAFETY: querying the page size requires no pointer arguments.
        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        if page <= 0
            || (actual != size as u64 && actual != size.next_multiple_of(page as usize) as u64)
        {
            return Err("Incompatible plug-in mapping size".into());
        }
        // SAFETY: a fresh unlinked mapping is exclusively owned until the
        // release publication. The child only reads after acquiring it.
        let ptr = unsafe {
            let raw = libc::mmap(
                std::ptr::null_mut(),
                size,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                file.as_raw_fd(),
                0,
            );
            if raw == libc::MAP_FAILED {
                return Err(format!(
                    "Cannot map plug-in memory: {}",
                    io::Error::last_os_error()
                ));
            }
            let Some(ptr) = NonNull::new(raw.cast::<Shared>()) else {
                libc::munmap(raw, size);
                return Err("Invalid plug-in mapping address".into());
            };
            if owner {
                std::ptr::write_bytes(raw.cast::<u8>(), 0, size);
            }
            ptr
        };
        // Closing the child's descriptor here leaves the mapping live and
        // prevents a later vendor subprocess from inheriting the capability.
        let map = Self::from_view(ptr, layout, owner.then_some(file));
        let header = map.data();
        let tag = [nonce as u64, (nonce >> 64) as u64];
        if owner {
            for (slot, value) in header.scope.iter().zip(tag) {
                slot.store(value, Relaxed);
            }
            header.publish(layout);
        } else if !header.matches(layout)
            || header
                .scope
                .iter()
                .zip(tag)
                .any(|(slot, expected)| slot.load(Acquire) != expected)
        {
            return Err("Incompatible plug-in mapping scope or strides".into());
        }
        Ok(map)
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: the last Arc exclusively owns the original view and length.
        unsafe {
            libc::munmap(self.ptr.as_ptr().cast(), self.layout.bytes() as usize);
        }
    }
}

#[test]
fn macos_private_mapping_validates_scope_size_and_both_strides() {
    let scope = "bbaaccdd00112233445566778899eeff";
    let layout = Layout::new(1, 2).unwrap();
    let map = Mapping::open(scope, true, layout).unwrap();
    let attach = |scope, layout| {
        Mapping::map_file(
            scope,
            false,
            layout,
            map.section.as_ref().unwrap().try_clone().unwrap(),
        )
    };
    assert!(attach("bbaaccdd00112233445566778899eefa", layout).is_err());
    assert!(attach(scope, Layout::new(2, 1).unwrap()).is_err());
    assert!(attach(scope, Layout::new(1, 1).unwrap()).is_err());
    let peer = attach(scope, layout).unwrap();
    assert!(peer.section.is_none());
    assert!(peer.healthy());
    map.fail();
    assert!(!peer.healthy());
    drop(map);
    assert!(!peer.healthy());
}
