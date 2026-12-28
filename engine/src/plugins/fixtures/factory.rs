//! Standalone, deliberately minimal Windows x64 test DLL. No component constructors.
use std::sync::atomic::{AtomicU8, Ordering};

static STATE: AtomicU8 = AtomicU8::new(0);

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> usize;
}

fn loaded(name: &str) -> bool {
    let wide: Vec<_> = name.encode_utf16().chain([0]).collect();
    unsafe { GetModuleHandleW(wide.as_ptr()) != 0 }
}

#[repr(C)]
struct Methods {
    query: usize,
    add_ref: usize,
    release: extern "system" fn(usize) -> u32,
    info: unsafe extern "system" fn(usize, *mut u8) -> i32,
    count: extern "system" fn(usize) -> i32,
    class: unsafe extern "system" fn(usize, i32, *mut u8) -> i32,
}

extern "system" fn release(_: usize) -> u32 {
    STATE.store(2, Ordering::SeqCst);
    0
}

unsafe extern "system" fn info(_: usize, out: *mut u8) -> i32 {
    unsafe {
        out.copy_from_nonoverlapping(b"Fixture\0".as_ptr(), 8);
        *out.add(448) = u8::from(loaded("Volatile.vst3"));
    }
    0
}

extern "system" fn count(_: usize) -> i32 {
    3
}

unsafe extern "system" fn class(_: usize, index: i32, out: *mut u8) -> i32 {
    let mut id = [
        0x33, 0x22, 0x11, 0, 0x55, 0x44, 0x77, 0x66, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff,
    ];
    id[15] -= index as u8;
    let category: &[u8] = if index == 1 {
        b"Component Controller Class\0"
    } else {
        b"Audio Module Class\0"
    };
    let name = format!("Processor {index}\0");
    unsafe {
        out.copy_from_nonoverlapping(id.as_ptr(), 16);
        out.add(20)
            .copy_from_nonoverlapping(category.as_ptr(), category.len());
        out.add(52)
            .copy_from_nonoverlapping(name.as_ptr(), name.len());
    }
    0
}

static FACTORY: &Methods = &Methods {
    query: 0,
    add_ref: 0,
    release,
    info,
    count,
    class,
};

#[unsafe(no_mangle)]
pub extern "system" fn InitDll() -> bool {
    STATE.swap(1, Ordering::SeqCst) == 0
}

#[unsafe(no_mangle)]
pub extern "system" fn GetPluginFactory() -> *const () {
    if loaded("Crash.vst3") {
        std::process::abort();
    }
    if loaded("Timeout.vst3") {
        std::thread::sleep(std::time::Duration::from_secs(60));
    }
    if STATE.load(Ordering::SeqCst) != 1 {
        return std::ptr::null();
    }
    std::ptr::addr_of!(FACTORY).cast()
}

#[unsafe(no_mangle)]
pub extern "system" fn ExitDll() -> bool {
    STATE.load(Ordering::SeqCst) == 2
}
