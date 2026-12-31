//! One private path and one dyld reference per invocation. Loading executes
//! native initializers, so only the previously approved snapshot may reach it.

mod snapshot;
pub(super) use snapshot::Snapshot;

use super::abi;
use std::{
    ffi::{CStr, CString, c_void},
    fs::Metadata,
    mem::MaybeUninit,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    sync::atomic::AtomicBool,
    time::Instant,
};

impl Snapshot<'_> {
    pub(super) fn invoke(
        &self,
        request: &[u8],
        cancelled: &AtomicBool,
        deadline: Instant,
    ) -> Result<Vec<u8>, String> {
        // Even an absolute dlopen path can be redirected by dyld overrides.
        if [
            "DYLD_LIBRARY_PATH",
            "DYLD_FRAMEWORK_PATH",
            "DYLD_IMAGE_SUFFIX",
            "DYLD_ROOT_PATH",
            "DYLD_VERSIONED_LIBRARY_PATH",
            "DYLD_VERSIONED_FRAMEWORK_PATH",
        ]
        .iter()
        .any(|key| std::env::var_os(key).is_some_and(|value| !value.is_empty()))
        {
            return Err("Cannot load a native Rust extension with dyld path overrides.".into());
        }
        let path = CString::new(self.path.as_os_str().as_bytes())
            .map_err(|_| "Invalid native extension path.")?;
        let check = || crate::scripts::check(cancelled, deadline);
        let metadata = self.verify(&check)?;
        check()?;
        let module = Module::open(&path)?;
        check()?;
        let entry = module.entry(&path, &metadata)?;
        // Opening a dylib can run initializers. Check the name and all bytes
        // again after resolution, before passing it the approved context.
        self.verify(check)?;
        // SAFETY: The module and snapshot outlive this synchronous call, even
        // if its receiver has timed out or discarded the job in the meantime.
        unsafe { abi::invoke(entry, request, cancelled, deadline) }
    }
}

struct Module(*mut c_void);

impl Module {
    fn open(path: &CStr) -> Result<Self, String> {
        // SAFETY: The caller holds the verified snapshot and its absolute path
        // through dlclose. Search only this image for the ABI entry point.
        let handle = unsafe {
            libc::dlopen(
                path.as_ptr(),
                libc::RTLD_NOW | libc::RTLD_LOCAL | libc::RTLD_FIRST,
            )
        };
        if handle.is_null() {
            return Err("Cannot load native Rust extension on macOS.".into());
        }
        Ok(Self(handle))
    }

    fn entry(&self, path: &CStr, file: &Metadata) -> Result<abi::Entry, String> {
        // SAFETY: This handle is live and the ABI export name is terminated.
        let address = unsafe { libc::dlsym(self.0, c"velto_extension_v1".as_ptr()) };
        if address.is_null() {
            return Err("Native Rust extension does not export velto_extension_v1.".into());
        }
        let mut info = MaybeUninit::<libc::Dl_info>::uninit();
        // SAFETY: dladdr fills the record on success. Its path is owned by
        // dyld and borrowed only while the module remains loaded.
        let same_path = unsafe {
            libc::dladdr(address, info.as_mut_ptr()) != 0 && {
                let loaded = info.assume_init().dli_fname;
                !loaded.is_null() && CStr::from_ptr(loaded) == path
            }
        };
        if !same_path || !executable_mapping(address as u64, file) {
            return Err("velto_extension_v1 must be executable code in the approved dylib.".into());
        }
        // SAFETY: macOS arm64 uses a common pointer representation here. The
        // approved extension is trusted to implement the v1 signature.
        Ok(unsafe { std::mem::transmute::<*mut c_void, abi::Entry>(address) })
    }
}

impl Drop for Module {
    fn drop(&mut self) {
        // SAFETY: Own exactly one successful dlopen reference, released once
        // on every exit, including lookup errors, cancellation and bad replies.
        unsafe { libc::dlclose(self.0) };
    }
}

fn executable_mapping(address: u64, file: &Metadata) -> bool {
    let mut region = MaybeUninit::<libc::proc_regionwithpathinfo>::zeroed();
    let size = size_of::<libc::proc_regionwithpathinfo>() as i32;
    // SAFETY: Query only this process, with a buffer of the requested flavor.
    let read = unsafe {
        libc::proc_pidinfo(
            libc::getpid(),
            libc::PROC_PIDREGIONPATHINFO,
            address,
            region.as_mut_ptr().cast(),
            size,
        )
    };
    if read != size {
        return false;
    }
    // SAFETY: The kernel returned the full record, including vnode metadata.
    matches_mapping(address, file, unsafe { region.assume_init_ref() })
}

fn matches_mapping(address: u64, file: &Metadata, region: &libc::proc_regionwithpathinfo) -> bool {
    let mapping = &region.prp_prinfo;
    let node = &region.prp_vip.vip_vi.vi_stat;
    // A region query can return the next region after a gap. Reject a data
    // export, a re-export, or a mapping of an earlier file at the same path.
    address % 4 == 0
        && address >= mapping.pri_address
        && address - mapping.pri_address < mapping.pri_size
        && mapping.pri_protection & libc::VM_PROT_EXECUTE as u32 != 0
        && mapping.pri_protection & libc::VM_PROT_WRITE as u32 == 0
        && node.vst_dev == file.dev() as u32
        && node.vst_ino == file.ino()
}

#[cfg(test)]
mod tests;
