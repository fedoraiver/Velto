//! The entry point can query the host before it returns an effect. Afterwards
//! the host-reserved slot identifies the instance, including on editor threads.
use super::{abi::*, automation::Writes, shared::FRAMES};
use std::{
    cell::Cell,
    ffi::c_void,
    ptr::null,
    sync::{
        OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

// Only activation may establish the layout. IOChanged can arrive much later,
// including from an editor thread that never runs the processor.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Configuration {
    id: u32,
    pub inputs: i32,
    pub outputs: i32,
    pub params: i32,
    programs: i32,
    pub flags: i32,
    pub latency: i32,
    set: Option<usize>,
    get: Option<usize>,
    pub replace: Option<usize>,
}

impl Configuration {
    // SAFETY: the effect is live and its ABI header is stable for this read.
    pub unsafe fn read(raw: *mut Effect) -> Self {
        unsafe {
            Self {
                id: (*raw).id,
                inputs: (*raw).inputs,
                outputs: (*raw).outputs,
                params: (*raw).params,
                programs: (*raw).programs,
                flags: (*raw).flags & (REPLACING | SYNTH | CHUNKS | EDITOR),
                latency: (*raw).latency,
                set: (*raw).set.map(|f| f as usize),
                get: (*raw).get.map(|f| f as usize),
                replace: (*raw).replace.map(|f| f as usize),
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Host {
    pub rate: u32,
    pub outputs: u32,
    pub offline: bool,
    pub midi: AtomicBool,
    pub approved: OnceLock<Configuration>,
    pub writes: Writes,
    pub changed: AtomicBool,
    pub editing: AtomicBool,
    pub size: AtomicU64,
}

thread_local! {
    static OPENING: Cell<*const Host> = const { Cell::new(null()) };
    static PROCESS: Cell<(*const Effect, *const Time)> = const { Cell::new((null(), null())) };
}

impl Host {
    // SAFETY: the caller supplies this host's live effect.
    pub unsafe fn configured(&self, raw: *mut Effect) -> bool {
        let Some(approved) = self.approved.get() else {
            return false;
        };
        if raw.is_null() || unsafe { Configuration::read(raw) } != *approved {
            self.changed.store(true, Ordering::Release);
            return false;
        }
        !self.changed.load(Ordering::Acquire)
    }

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
        0 if !in_process => {
            // An editor can report an edit even if it selected exactly the
            // last scheduled value. This never implicitly saves a gesture.
            if let Some(slot) = host.writes.get().and_then(|w| w.get(index as usize)) {
                slot.invalidate();
            }
            0
        }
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
        // SAFETY: the notifying effect lends its header for this call.
        13 => isize::from(unsafe { host.configured(effect) }),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vst2_repeated_io_notifications_only_retire_changed_configurations() {
        fn notify(effect: &mut Effect) -> isize {
            // SAFETY: only the host callback sees this local metadata.
            unsafe { callback(effect, 13, 0, 0, std::ptr::null_mut(), 0.) }
        }

        let changes: [fn(&mut Effect); 8] = [
            |e| e.inputs = 2,
            |e| e.outputs = 4,
            |e| e.params += 1,
            |e| e.programs += 1,
            |e| e.latency += 1,
            |e| e.id += 1,
            |e| e.flags &= !REPLACING,
            |e| e.flags |= CHUNKS,
        ];
        for change in changes {
            let host = Host::default();
            // SAFETY: the ABI header contains only integers, raw pointers
            // and nullable function pointers. No plug-in code is installed.
            let mut effect: Effect = unsafe { std::mem::zeroed() };
            effect.host = &host;
            effect.outputs = 2;
            effect.id = 42;
            effect.flags = REPLACING;
            assert_eq!(notify(&mut effect), 0);
            let approved = unsafe { Configuration::read(&mut effect) };
            assert!(host.approved.set(approved).is_ok());
            assert_eq!(notify(&mut effect), 1);
            assert_eq!(notify(&mut effect), 1);
            change(&mut effect);
            assert_eq!(notify(&mut effect), 0);
            assert!(host.changed.load(Ordering::Acquire));
            effect.inputs = 0;
            effect.outputs = 2;
            effect.params = 0;
            effect.programs = 0;
            effect.latency = 0;
            effect.id = 42;
            effect.flags = REPLACING;
            assert_eq!(notify(&mut effect), 0);
        }
    }
}
