//! Core Foundation ownership is confined to the calling control thread.
use std::{
    ffi::c_void,
    io,
    path::Path,
    ptr::{null, null_mut},
};

type Ref = *const c_void;
const UTF8: u32 = 0x0800_0100;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFRunLoopDefaultMode: Ref;
    fn CFRunLoopRunInMode(mode: Ref, seconds: f64, return_after_source: u8) -> i32;
    fn CFRelease(value: Ref);
    fn CFGetTypeID(value: Ref) -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFDictionaryGetTypeID() -> usize;
    fn CFDataCreate(allocator: Ref, bytes: *const u8, length: isize) -> Ref;
    fn CFPropertyListCreateWithData(
        allocator: Ref,
        data: Ref,
        options: usize,
        format: *mut isize,
        error: *mut Ref,
    ) -> Ref;
    fn CFDictionaryGetValue(dictionary: Ref, key: Ref) -> Ref;
    fn CFStringCreateWithBytes(
        allocator: Ref,
        bytes: *const u8,
        length: isize,
        encoding: u32,
        external: u8,
    ) -> Ref;
    fn CFStringGetLength(string: Ref) -> isize;
    fn CFStringGetCharacters(string: Ref, range: Range, buffer: *mut u16);
    fn CFURLCreateFromFileSystemRepresentation(
        allocator: Ref,
        bytes: *const u8,
        len: isize,
        directory: u8,
    ) -> Ref;
    fn CFBundleCreate(allocator: Ref, url: Ref) -> Ref;
    fn CFBundleCopyExecutableURL(bundle: Ref) -> Ref;
    fn CFURLGetFileSystemRepresentation(url: Ref, resolve: u8, buffer: *mut u8, size: isize) -> u8;
    fn CFUserNotificationDisplayAlert(
        timeout: f64,
        flags: usize,
        icon: Ref,
        sound: Ref,
        localization: Ref,
        header: Ref,
        message: Ref,
        default_button: Ref,
        alternate_button: Ref,
        other: Ref,
        response: *mut usize,
    ) -> i32;
}

#[repr(C)]
struct Range {
    start: isize,
    len: isize,
}

pub(in super::super) struct Owned(Ref);

// SAFETY: value is a live, borrowed CF object or null.
pub(in super::super) unsafe fn text(value: Ref, limit: usize) -> Option<String> {
    unsafe {
        if value.is_null() || CFGetTypeID(value) != CFStringGetTypeID() {
            return None;
        }
        let len = CFStringGetLength(value);
        if !(1..=limit as isize).contains(&len) {
            return None;
        }
        let mut buf = vec![0; len as usize];
        CFStringGetCharacters(value, Range { start: 0, len }, buf.as_mut_ptr());
        String::from_utf16(&buf)
            .ok()
            .filter(|s| s.len() <= limit && !s.chars().any(char::is_control))
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: every instance holds a non-null Create or Copy reference.
        unsafe { CFRelease(self.0) }
    }
}

impl Owned {
    pub(in super::super) fn as_ptr(&self) -> Ref {
        self.0
    }

    pub(in super::super) fn new(value: Ref) -> io::Result<Self> {
        if value.is_null() {
            Err(io::Error::other("Cannot read plug-in bundle"))
        } else {
            Ok(Self(value))
        }
    }

    pub(in super::super) fn string(s: &str) -> io::Result<Self> {
        // SAFETY: the UTF-8 input is borrowed only until the copy completes.
        Self::new(unsafe { CFStringCreateWithBytes(null(), s.as_ptr(), s.len() as isize, UTF8, 0) })
    }
}

// Parse the bounded data directly. A CFBundle in the engine would cache
// Info.plist across discoveries and could resolve a different executable.
pub(super) fn executable(bytes: &[u8]) -> io::Result<String> {
    let invalid = || io::Error::other("Invalid CFBundleExecutable in Info.plist");
    // SAFETY: type-check every borrowed plist value while its dictionary lives.
    unsafe {
        let data = Owned::new(CFDataCreate(null(), bytes.as_ptr(), bytes.len() as isize))?;
        let dict = Owned::new(CFPropertyListCreateWithData(
            null(),
            data.0,
            0,
            null_mut(),
            null_mut(),
        ))?;
        if CFGetTypeID(dict.0) != CFDictionaryGetTypeID() {
            return Err(invalid());
        }
        let key = Owned::string("CFBundleExecutable")?;
        let value = CFDictionaryGetValue(dict.0, key.0);
        if value.is_null() || CFGetTypeID(value) != CFStringGetTypeID() {
            return Err(invalid());
        }
        let len = CFStringGetLength(value);
        if !(1..=255).contains(&len) {
            return Err(invalid());
        }
        let mut buf = vec![0; len as usize];
        CFStringGetCharacters(value, Range { start: 0, len }, buf.as_mut_ptr());
        let name = String::from_utf16(&buf).map_err(|_| invalid())?;
        if name == "."
            || name == ".."
            || name.contains(['/', '\\', ':'])
            || name.chars().any(char::is_control)
        {
            return Err(invalid());
        }
        Ok(name)
    }
}

// The SDK opens a bundle by URL. Check its actual executable selection
// against the verified file before allowing any bundle initializer to run.
pub(in super::super) fn bundle(path: &Path, binary: &Path) -> io::Result<Owned> {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
    let bytes = path.as_os_str().as_bytes();
    // SAFETY: the URLs own their representations. The output includes a
    // trailing NUL and cannot exceed the supplied buffer.
    unsafe {
        let url = Owned::new(CFURLCreateFromFileSystemRepresentation(
            null(),
            bytes.as_ptr(),
            bytes.len() as isize,
            1,
        ))?;
        let bundle = Owned::new(CFBundleCreate(null(), url.0))?;
        let url = Owned::new(CFBundleCopyExecutableURL(bundle.0))?;
        let mut buf = [0u8; 4096];
        if CFURLGetFileSystemRepresentation(url.0, 1, buf.as_mut_ptr(), buf.len() as isize) == 0
            || Path::new(OsStr::from_bytes(buf.split(|&c| c == 0).next().unwrap())) != binary
        {
            return Err(io::Error::other(
                "The bundle selected a different plug-in executable",
            ));
        }
        Ok(bundle)
    }
}

pub(in super::super) fn confirm(message: &str, no: &str, yes: &str) -> bool {
    let (Ok(title), Ok(message), Ok(no), Ok(yes)) = (
        Owned::string("Velto · Plug-ins"),
        Owned::string(message),
        Owned::string(no),
        Owned::string(yes),
    ) else {
        return false;
    };
    let mut response = 0;
    // SAFETY: synchronous alert, no callback. Only an explicit alternate
    // button response grants this one request. Return and errors deny.
    unsafe {
        CFUserNotificationDisplayAlert(
            0.,
            0,
            null(),
            null(),
            null(),
            title.0,
            message.0,
            no.0,
            yes.0,
            null(),
            &mut response,
        ) == 0
            && response == 1
    }
}

#[cfg(not(test))]
pub(in super::super) fn pump() {
    service(0.);
}

pub(in super::super) fn service(seconds: f64) {
    // SAFETY: service at most one ready source on the child control thread.
    // Never enter the run loop on the engine's audio callback.
    unsafe {
        CFRunLoopRunInMode(kCFRunLoopDefaultMode, seconds, 1);
    }
}
