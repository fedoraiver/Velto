//! Scanner-only CLAP factory. Creating an instance is a test failure.
use std::{
    ffi::{CStr, c_char, c_void},
    ptr::null,
};

#[repr(C)]
pub struct Entry {
    version: [u32; 3],
    init: unsafe extern "C" fn(*const c_char) -> bool,
    deinit: extern "C" fn(),
    factory: unsafe extern "C" fn(*const c_char) -> *const Factory,
}
#[repr(C)]
struct Factory {
    count: extern "C" fn(*const Factory) -> u32,
    get: extern "C" fn(*const Factory, u32) -> *const Descriptor,
    create: extern "C" fn(*const Factory, *const c_void, *const c_char) -> *const c_void,
}
#[repr(C)]
struct Descriptor {
    version: [u32; 3],
    id: *const c_char,
    name: *const c_char,
    vendor: *const c_char,
    other: [*const c_char; 6],
}
// SAFETY: all descriptor data has immutable static storage.
unsafe impl Sync for Descriptor {}

unsafe extern "C" fn init(path: *const c_char) -> bool {
    unsafe { CStr::from_ptr(path) }
        .to_bytes()
        .ends_with(b"Mock.CLAP")
}
extern "C" fn deinit() {}
unsafe extern "C" fn factory(name: *const c_char) -> *const Factory {
    if unsafe { CStr::from_ptr(name) } == c"clap.plugin-factory" {
        &FACTORY
    } else {
        null()
    }
}
extern "C" fn count(_: *const Factory) -> u32 {
    3
}
extern "C" fn get(_: *const Factory, i: u32) -> *const Descriptor {
    &DESCRIPTORS[i as usize]
}
extern "C" fn create(_: *const Factory, _: *const c_void, _: *const c_char) -> *const c_void {
    std::process::exit(92)
}
const fn descriptor(id: &'static CStr) -> Descriptor {
    Descriptor {
        version: [1, 2, 0],
        id: id.as_ptr(),
        name: c"Fixture".as_ptr(),
        vendor: null(),
        other: [null(); 6],
    }
}
static DESCRIPTORS: [Descriptor; 3] = [
    descriptor(c"org.example.Test"),
    descriptor(c"org.example.test"),
    descriptor(c"00112233445566778899AABBCCDDEEFF"),
];
static FACTORY: Factory = Factory { count, get, create };

#[unsafe(no_mangle)]
pub static clap_entry: Entry = Entry {
    version: [1, 2, 0],
    init,
    deinit,
    factory,
};
