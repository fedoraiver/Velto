//! Worker-local C layouts from free-audio/clap 1.2.11, include/clap.
//! Unused ABI function slots are opaque. No native pointer enters the IPC.
use std::ffi::{c_char, c_void};

pub(super) type Handle = *const Plugin;

#[repr(C)]
pub(super) struct Host {
    pub version: [u32; 3],
    pub data: *const c_void,
    pub name: *const c_char,
    pub vendor: *const c_char,
    pub url: *const c_char,
    pub release: *const c_char,
    pub extension: unsafe extern "C" fn(*const Host, *const c_char) -> *const c_void,
    pub restart: unsafe extern "C" fn(*const Host),
    pub process: unsafe extern "C" fn(*const Host),
    pub callback: unsafe extern "C" fn(*const Host),
}

#[repr(C)]
pub(super) struct Plugin {
    pub descriptor: *const c_void,
    pub data: *mut c_void,
    pub init: Option<unsafe extern "C" fn(Handle) -> bool>,
    pub destroy: Option<unsafe extern "C" fn(Handle)>,
    pub activate: Option<unsafe extern "C" fn(Handle, f64, u32, u32) -> bool>,
    pub deactivate: Option<unsafe extern "C" fn(Handle)>,
    pub start: Option<unsafe extern "C" fn(Handle) -> bool>,
    pub stop: Option<unsafe extern "C" fn(Handle)>,
    pub reset: Option<unsafe extern "C" fn(Handle)>,
    pub process: Option<unsafe extern "C" fn(Handle, *const Process) -> i32>,
    pub extension: Option<unsafe extern "C" fn(Handle, *const c_char) -> *const c_void>,
    pub callback: Option<unsafe extern "C" fn(Handle)>,
}

#[repr(C)]
pub(super) struct Ports<T> {
    pub count: Option<unsafe extern "C" fn(Handle, bool) -> u32>,
    pub get: Option<unsafe extern "C" fn(Handle, u32, bool, *mut T) -> bool>,
}
#[repr(C)]
pub(super) struct HostNotePorts {
    pub supported: unsafe extern "C" fn(*const Host) -> u32,
    pub rescan: unsafe extern "C" fn(*const Host, u32),
}
#[repr(C)]
pub(super) struct AudioPort {
    pub id: u32,
    pub name: [u8; 256],
    pub flags: u32,
    pub channels: u32,
    pub kind: *const c_char,
    pub pair: u32,
}
#[repr(C)]
pub(super) struct NotePort {
    pub id: u32,
    pub supported: u32,
    pub preferred: u32,
    pub name: [u8; 256],
}
#[repr(C)]
pub(super) struct Render {
    pub realtime_only: unsafe extern "C" fn(Handle) -> bool,
    pub set: unsafe extern "C" fn(Handle, i32) -> bool,
}
#[repr(C)]
pub(super) struct Frames {
    pub get: unsafe extern "C" fn(Handle) -> u32,
}
#[repr(C)]
pub(super) struct Params {
    pub count: unsafe extern "C" fn(Handle) -> u32,
    pub info: unsafe extern "C" fn(Handle, u32, *mut ParamInfo) -> bool,
    pub value: unsafe extern "C" fn(Handle, u32, *mut f64) -> bool,
    pub to_text: *const (),
    pub from_text: *const (),
    pub flush: *const (),
}
#[repr(C)]
pub(super) struct ParamInfo {
    pub id: u32,
    pub flags: u32,
    pub cookie: *mut c_void,
    pub name: [u8; 256],
    pub module: [u8; 1024],
    pub min: f64,
    pub max: f64,
    pub default: f64,
}

#[repr(C)]
pub(super) struct State {
    pub save: unsafe extern "C" fn(Handle, *const Writer) -> bool,
    pub load: unsafe extern "C" fn(Handle, *const Reader) -> bool,
}
#[repr(C)]
pub(super) struct Writer {
    pub ctx: *mut c_void,
    pub write: unsafe extern "C" fn(*const Writer, *const u8, u64) -> i64,
}
#[repr(C)]
pub(super) struct Reader {
    pub ctx: *mut c_void,
    pub read: unsafe extern "C" fn(*const Reader, *mut u8, u64) -> i64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Header {
    pub size: u32,
    pub time: u32,
    pub space: u16,
    pub kind: u16,
    pub flags: u32,
}

impl Header {
    pub(super) fn new<T>(kind: u16, time: u32) -> Self {
        Self {
            size: size_of::<T>() as u32,
            time,
            space: 0,
            kind,
            flags: 0,
        }
    }
}

#[repr(C)]
pub(super) struct Note {
    pub header: Header,
    pub note_id: i32,
    pub port: i16,
    pub channel: i16,
    pub key: i16,
    pub velocity: f64,
}

#[repr(C)]
pub(super) struct Expression {
    pub header: Header,
    pub expression_id: i32,
    pub note_id: i32,
    pub port: i16,
    pub channel: i16,
    pub key: i16,
    pub value: f64,
}

#[repr(C)]
pub(super) struct Midi {
    pub header: Header,
    pub port: u16,
    pub data: [u8; 3],
}

#[repr(C)]
pub(super) struct Value {
    pub header: Header,
    pub id: u32,
    pub cookie: *mut c_void,
    pub note_id: i32,
    pub port: i16,
    pub channel: i16,
    pub key: i16,
    pub value: f64,
}

#[repr(C)]
pub(super) struct Transport {
    pub header: Header,
    pub flags: u32,
    pub beats: i64,
    pub seconds: i64,
    pub tempo: f64,
    pub tempo_inc: f64,
    pub loop_start: i64,
    pub loop_end: i64,
    pub loop_start_seconds: i64,
    pub loop_end_seconds: i64,
    pub bar: i64,
    pub bar_number: i32,
    pub numerator: u16,
    pub denominator: u16,
}
#[repr(C)]
pub(super) struct Input {
    pub ctx: *const c_void,
    pub size: unsafe extern "C" fn(*const Input) -> u32,
    pub get: unsafe extern "C" fn(*const Input, u32) -> *const Header,
}
#[repr(C)]
pub(super) struct Output {
    pub ctx: *mut c_void,
    pub push: unsafe extern "C" fn(*const Output, *const Header) -> bool,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct Audio {
    pub data32: *mut *mut f32,
    pub data64: *mut *mut f64,
    pub channels: u32,
    pub latency: u32,
    pub constant_mask: u64,
}
#[repr(C)]
pub(super) struct Process {
    pub steady: i64,
    pub frames: u32,
    pub transport: *const Transport,
    pub inputs: *const Audio,
    pub outputs: *mut Audio,
    pub input_count: u32,
    pub output_count: u32,
    pub events: *const Input,
    pub outgoing: *const Output,
}

const _: () = {
    assert!(size_of::<Host>() == 88 && size_of::<Plugin>() == 96);
    assert!(size_of::<ParamInfo>() == 1320 && size_of::<Params>() == 48);
    assert!(size_of::<AudioPort>() == 288 && size_of::<NotePort>() == 268);
    assert!(size_of::<Ports<AudioPort>>() == 16 && size_of::<HostNotePorts>() == 16);
    assert!(size_of::<Midi>() == 24 && std::mem::offset_of!(Midi, data) == 18);
    assert!(size_of::<Value>() == 56 && size_of::<Note>() == 40);
    assert!(size_of::<Expression>() == 40 && std::mem::offset_of!(Expression, value) == 32);
    assert!(size_of::<Transport>() == 104 && size_of::<Audio>() == 32);
    assert!(size_of::<Process>() == 64 && size_of::<Header>() == 16);
    assert!(size_of::<State>() == 16 && size_of::<Writer>() == 16 && size_of::<Reader>() == 16);
};
