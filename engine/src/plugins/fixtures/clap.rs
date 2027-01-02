//! Scanner-only CLAP factory. Creating an instance is a test failure.
#[path = "../clap_ffi/mod.rs"]
mod clap_ffi;
use clap_ffi::{
    CLAP_PLUGIN_FACTORY_ID, clap_host, clap_plugin, clap_plugin_descriptor as Descriptor,
    clap_plugin_entry as Entry, clap_plugin_factory as Factory, clap_version,
};
use std::{
    ffi::{CStr, c_char, c_void},
    ptr::null,
};

const VERSION: clap_version = clap_version {
    revision: 0,
    ..clap_ffi::VERSION
};

// SAFETY: all descriptor data has immutable static storage.
unsafe impl Sync for Descriptor {}

unsafe extern "C" fn init(path: *const c_char) -> bool {
    unsafe { CStr::from_ptr(path) }
        .to_bytes()
        .ends_with(b"Mock.CLAP")
}
extern "C" fn deinit() {}
unsafe extern "C" fn factory(name: *const c_char) -> *const c_void {
    if unsafe { CStr::from_ptr(name) } == CLAP_PLUGIN_FACTORY_ID {
        (&raw const FACTORY).cast()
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
extern "C" fn create(
    _: *const Factory,
    _: *const clap_host,
    _: *const c_char,
) -> *const clap_plugin {
    std::process::exit(92)
}
const fn descriptor(id: &'static CStr) -> Descriptor {
    Descriptor {
        clap_version: VERSION,
        id: id.as_ptr(),
        name: c"Fixture".as_ptr(),
        vendor: null(),
        url: null(),
        manual_url: null(),
        support_url: null(),
        version: null(),
        description: null(),
        features: null(),
    }
}
static DESCRIPTORS: [Descriptor; 3] = [
    descriptor(c"org.example.Test"),
    descriptor(c"org.example.test"),
    descriptor(c"00112233445566778899AABBCCDDEEFF"),
];
static FACTORY: Factory = Factory {
    get_plugin_count: Some(count),
    get_plugin_descriptor: Some(get),
    create_plugin: Some(create),
};

#[unsafe(no_mangle)]
pub static clap_entry: Entry = Entry {
    clap_version: VERSION,
    init: Some(init),
    deinit: Some(deinit),
    get_factory: Some(factory),
};
