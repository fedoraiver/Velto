//! 64-bit VST 2.x wire layout. Only the prefix through the single-precision
//! replacing callback is read. The module allocates and destroys the effect.
use super::{Host, shared::mpe};
use std::{ffi::c_void, mem::offset_of, ptr::null_mut};

pub(super) type Callback =
    unsafe extern "C" fn(*mut Effect, i32, i32, isize, *mut c_void, f32) -> isize;
pub(super) type Entry = unsafe extern "C" fn(Callback) -> *mut Effect;
pub(super) type Replace = unsafe extern "C" fn(*mut Effect, *mut *mut f32, *mut *mut f32, i32);
pub(super) type Set = unsafe extern "C" fn(*mut Effect, i32, f32);

#[repr(C)]
pub(super) struct Effect {
    pub magic: i32,
    pub dispatch: Option<Callback>,
    _accumulate: *const c_void,
    pub set: Option<Set>,
    pub get: Option<unsafe extern "C" fn(*mut Effect, i32) -> f32>,
    pub programs: i32,
    pub params: i32,
    pub inputs: i32,
    pub outputs: i32,
    pub flags: i32,
    pub host: *const Host,
    _reserved: usize,
    pub latency: i32,
    _quality: [i32; 3],
    _object: *mut c_void,
    _user: *mut c_void,
    pub id: u32,
    _version: i32,
    pub replace: Option<Replace>,
}

pub(super) const EDITOR: i32 = 1;
pub(super) const REPLACING: i32 = 1 << 4;
pub(super) const CHUNKS: i32 = 1 << 5;
pub(super) const SYNTH: i32 = 1 << 8;

#[repr(i32)]
pub(super) enum Op {
    Open = 0,
    Close = 1,
    SetProgram = 2,
    GetProgram = 3,
    ParameterName = 8,
    SampleRate = 10,
    BlockSize = 11,
    Mains = 12,
    EditorRect = 13,
    EditorOpen = 14,
    EditorClose = 15,
    EditorIdle = 19,
    GetChunk = 23,
    SetChunk = 24,
    Events = 25,
    Automatable = 26,
    ConnectInput = 31,
    ConnectOutput = 32,
    Category = 35,
    Name = 45,
    Vendor = 47,
    Product = 48,
    CanDo = 51,
    Tail = 52,
    Start = 71,
    Stop = 72,
}

#[derive(Clone, Copy)]
pub(super) struct Handle {
    pub raw: *mut Effect,
    pub dispatch: Callback,
}

impl Handle {
    // SAFETY: ptr must match the opcode and remain valid for the entire call.
    pub unsafe fn send(
        self,
        op: Op,
        index: i32,
        value: isize,
        ptr: *mut c_void,
        opt: f32,
    ) -> isize {
        unsafe { (self.dispatch)(self.raw, op as i32, index, value, ptr, opt) }
    }

    pub fn command(self, op: Op, index: i32, value: isize) -> isize {
        // SAFETY: only scalar commands use this helper. The owning instance
        // retains the DLL and effect through the final close command.
        unsafe { self.send(op, index, value, null_mut(), 0.) }
    }
}

#[repr(C)]
#[derive(Default)]
pub(super) struct Time {
    pub sample: f64,
    pub rate: f64,
    pub nanos: f64,
    pub quarter: f64,
    pub tempo: f64,
    pub bar: f64,
    pub cycle_start: f64,
    pub cycle_end: f64,
    pub numerator: i32,
    pub denominator: i32,
    pub smpte: i32,
    pub smpte_rate: i32,
    pub clock: i32,
    pub flags: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct Midi {
    pub kind: i32,
    pub size: i32,
    pub delta: i32,
    pub flags: i32,
    pub length: i32,
    pub offset: i32,
    pub data: [u8; 4],
    pub detune: i8,
    pub release: u8,
    pub reserved: [u8; 2],
}

// Sustain, sostenuto, hold 2, all notes off, then all sound off. Reserve
// room for every channel on top of the full release and attack budget.
pub(super) const STOP_CONTROLLERS: [u8; 5] = [64, 66, 69, 123, 120];
pub(super) const MAX_EVENTS: usize = mpe::MESSAGES + 16 * STOP_CONTROLLERS.len();
#[repr(C)]
pub(super) struct Events {
    pub count: i32,
    pub reserved: isize,
    pub items: [*mut Midi; MAX_EVENTS],
}

#[repr(C)]
pub(super) struct Rect {
    pub top: i16,
    pub left: i16,
    pub bottom: i16,
    pub right: i16,
}

const _: () = assert!(
    size_of::<Effect>() == 128
        && offset_of!(Effect, dispatch) == 8
        && offset_of!(Effect, host) == 64
        && offset_of!(Effect, latency) == 80
        && offset_of!(Effect, id) == 112
        && offset_of!(Effect, replace) == 120
        && size_of::<Time>() == 88
        && offset_of!(Time, flags) == 84
        && size_of::<Midi>() == 32
        && offset_of!(Midi, data) == 24
        && offset_of!(Events, items) == 16
        && size_of::<Rect>() == 8
);
