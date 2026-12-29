//! The entry point can query the host before it returns an effect. Afterwards
//! the host-reserved slot identifies the instance, including on editor threads.
use super::{abi::*, shared::FRAMES};
use std::{
    cell::Cell,
    ffi::c_void,
    ptr::null,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};

#[derive(Default)]
pub(super) struct Host {
    pub rate: u32,
    pub outputs: u32,
    pub offline: bool,
    pub midi: AtomicBool,
    pub changed: AtomicBool,
    pub editing: AtomicBool,
    pub size: AtomicU64,
}

thread_local! {
    static OPENING: Cell<*const Host> = const { Cell::new(null()) };
    static PROCESS: Cell<(*const Effect, *const Time)> = const { Cell::new((null(), null())) };
}

impl Host {
    // SAFETY: the caller retains this stable allocation through effect close.
    pub unsafe fn create(&self, entry: Entry) -> *mut Effect {
        let previous = OPENING.replace(self);
        let raw = unsafe { entry(callback) };
        OPENING.set(previous);
        raw
    }
}

// The clock is borrowed only by synchronous calls on the processing thread.
// A concurrent editor callback cannot observe a partially updated timeline.
#[cfg(not(test))]
pub(super) fn timed<T>(handle: Handle, time: &Time, run: impl FnOnce() -> T) -> T {
    let previous = PROCESS.replace((handle.raw, time));
    let result = run();
    PROCESS.set(previous);
    result
}

unsafe extern "C" fn callback(
    effect: *mut Effect,
    op: i32,
    index: i32,
    value: isize,
    ptr: *mut c_void,
    _: f32,
) -> isize {
    match op {
        1 => return 2400, // Host version
        17 => return FRAMES as isize,
        22 => return 1, // Replacing
        32 | 33 if !ptr.is_null() => {
            // SAFETY: the vendor and product requests supply at least 64 bytes.
            let name = b"Velto\0";
            unsafe { name.as_ptr().copy_to_nonoverlapping(ptr.cast(), name.len()) };
            return 1;
        }
        34 | 38 => return 1, // Vendor version and English
        _ => {}
    }

    let mut host = OPENING.get();
    if host.is_null() && !effect.is_null() {
        // SAFETY: after entry the reserved slot points to this instance's host.
        host = unsafe { (*effect).host };
    }
    let Some(host) = (unsafe { host.as_ref() }) else {
        return 0;
    };
    let (processing, time) = PROCESS.get();
    let in_process = !effect.is_null() && processing == effect;
    match op {
        4 => {
            // Pin queries use the inverse convention: zero means connected.
            let connected = if value == 0 {
                !effect.is_null() && (0..2).contains(&index) && unsafe { (*effect).inputs == 2 }
            } else {
                (0..32).contains(&index) && host.outputs & (1 << (index / 2)) != 0
            };
            isize::from(!connected)
        }
        6 => {
            host.midi.store(true, Ordering::Release);
            1
        }
        7 if in_process => time as isize,
        13 => {
            // Changing a running graph requires a new approved launch.
            host.changed.store(true, Ordering::Release);
            0
        }
        15 if host.editing.load(Ordering::Acquire)
            && (1..=8192).contains(&index)
            && (1..=8192).contains(&value) =>
        {
            host.size
                .store(((index as u64) << 32) | value as u64, Ordering::Release);
            1
        }
        16 => host.rate as isize,
        23 if host.offline => 4,
        23 if in_process => 2,
        23 => 1,
        24 => 2, // Read automation only
        37 if !ptr.is_null() => {
            // SAFETY: each capability is a terminated string. Stop at the
            // first mismatch, including a premature NUL. Never scan unboundedly.
            let matches = |name: &[u8]| {
                name.iter()
                    .enumerate()
                    .all(|(i, &b)| unsafe { *ptr.cast::<u8>().add(i) == b })
            };
            isize::from(
                matches(b"sendVstEvents\0")
                    || matches(b"sendVstMidiEvent\0")
                    || matches(b"sendVstTimeInfo\0")
                    || matches(b"startStopProcess\0")
                    || (!host.offline && matches(b"sizeWindow\0")),
            )
        }
        // No MIDI output, host transport control or implicit history writes.
        _ => 0,
    }
}
