//! Compile with --emit=metadata. This check never links a module or calls a callback.
#[path = "../../engine/src/plugins/clap_ffi/mod.rs"]
mod clap_ffi;

use clap_ffi::*;
use std::ffi::{c_char, c_void};

// A layout check alone cannot detect an incorrect calling convention, pointer
// direction or return type. Type-check the generated fields at the FFI boundary.
const _: fn(clap_plugin_entry, clap_plugin_factory, clap_plugin, clap_host) =
    |entry, factory, plugin, host| {
        let _: Option<unsafe extern "C" fn(*const c_char) -> *const c_void> = entry.get_factory;
        let _: Option<
            unsafe extern "C" fn(
                *const clap_plugin_factory,
                *const clap_host,
                *const c_char,
            ) -> *const clap_plugin,
        > = factory.create_plugin;
        let _: Option<unsafe extern "C" fn(*const clap_plugin)> = plugin.reset;
        let _: Option<unsafe extern "C" fn(*const clap_plugin, *const clap_process) -> i32> =
            plugin.process;
        let _: Option<unsafe extern "C" fn(*const clap_host, *const c_char) -> *const c_void> =
            host.get_extension;
    };

const _: fn(clap_istream, clap_ostream, clap_input_events, clap_output_events, clap_plugin_gui) =
    |input, output, events, sink, gui| {
        let _: Option<unsafe extern "C" fn(*const clap_istream, *mut c_void, u64) -> i64> =
            input.read;
        let _: Option<unsafe extern "C" fn(*const clap_ostream, *const c_void, u64) -> i64> =
            output.write;
        let _: Option<
            unsafe extern "C" fn(*const clap_input_events, u32) -> *const clap_event_header,
        > = events.get;
        let _: Option<
            unsafe extern "C" fn(*const clap_output_events, *const clap_event_header) -> bool,
        > = sink.try_push;
        let _: Option<unsafe extern "C" fn(*const clap_plugin, *const clap_window) -> bool> =
            gui.set_parent;
    };
