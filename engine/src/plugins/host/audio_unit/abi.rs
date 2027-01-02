//! macOS arm64 C ABI from AudioToolbox/{AudioComponent,AUComponent,
//! AudioUnitProperties,MusicDevice}.h and CoreAudioTypes/CoreAudioBaseTypes.h.
use crate::plugins::macos::registry::Component;
use std::{ffi::c_void, mem::offset_of};

pub(super) type Unit = *mut c_void;
pub(super) const GLOBAL: u32 = 0;
pub(super) const INPUT: u32 = 1;
pub(super) const OUTPUT: u32 = 2;
pub(super) const CLASS_INFO: u32 = 0;
pub(super) const PARAM_LIST: u32 = 3;
pub(super) const PARAM_INFO: u32 = 4;
pub(super) const STREAM_FORMAT: u32 = 8;
pub(super) const ELEMENT_COUNT: u32 = 11;
pub(super) const LATENCY: u32 = 12;
pub(super) const MAX_FRAMES: u32 = 14;
pub(super) const TAIL: u32 = 20;
pub(super) const RENDER_CALLBACK: u32 = 23;
pub(super) const OFFLINE: u32 = 37;
pub(super) const DOCUMENT: u32 = 50;
pub(super) const INVALID_PROPERTY: i32 = -10879;
pub(super) const SILENCE: u32 = 1 << 4;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Stream {
    pub rate: f64,
    pub format: u32,
    pub flags: u32,
    pub packet_bytes: u32,
    pub frames: u32,
    pub frame_bytes: u32,
    pub channels: u32,
    pub bits: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Parameter {
    pub name: [u8; 52],
    pub unit_name: *const c_void,
    pub clump: u32,
    pub cf_name: *const c_void,
    pub unit: u32,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub flags: u32,
}
impl Default for Parameter {
    fn default() -> Self {
        // SAFETY: all fields are numeric or nullable pointers.
        unsafe { std::mem::zeroed() }
    }
}

#[repr(C)]
#[derive(Default)]
pub(super) struct Time {
    pub sample: f64,
    host: u64,
    rate_scalar: f64,
    word_clock: u64,
    smpte: [u32; 6],
    pub flags: u32,
    reserved: u32,
}
impl Time {
    pub(super) fn new(sample: i64) -> Self {
        Self {
            sample: sample as f64,
            flags: 1,
            ..Default::default()
        }
    }
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub(super) struct Buffer {
    pub channels: u32,
    pub bytes: u32,
    pub data: *mut f32,
}

// Only allocate two entries on the output side. Input callbacks receive
// an Apple flexible array, which can have room for just one entry.
#[repr(C)]
pub(super) struct List {
    pub count: u32,
    pub buffers: [Buffer; 2],
}

#[repr(C)]
pub(super) struct Callback {
    pub pull: unsafe extern "C" fn(*mut c_void, *mut u32, *const Time, u32, u32, *mut List) -> i32,
    pub context: *mut c_void,
}

const _: () = {
    assert!(size_of::<Stream>() == 40 && offset_of!(Stream, channels) == 28);
    assert!(size_of::<Time>() == 64 && offset_of!(Time, flags) == 56);
    assert!(size_of::<Buffer>() == 16 && offset_of!(List, buffers) == 8);
    assert!(size_of::<Callback>() == 16);
    assert!(
        size_of::<Parameter>() == 104
            && offset_of!(Parameter, cf_name) == 72
            && offset_of!(Parameter, flags) == 96
    );
};

#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {
    pub fn AudioComponentInstanceNew(component: Component, unit: *mut Unit) -> i32;
    pub fn AudioComponentInstantiate(
        component: Component,
        options: u32,
        completion: &block2::Block<dyn Fn(Unit, i32)>,
    );
    pub fn AudioComponentInstanceGetComponent(unit: Unit) -> Component;
    pub fn AudioComponentInstanceCanDo(unit: Unit, selector: i16) -> u8;
    pub fn AudioComponentInstanceDispose(unit: Unit) -> i32;
    pub fn AudioUnitGetPropertyInfo(
        unit: Unit,
        id: u32,
        scope: u32,
        bus: u32,
        bytes: *mut u32,
        writable: *mut u8,
    ) -> i32;
    pub fn AudioUnitGetProperty(
        unit: Unit,
        id: u32,
        scope: u32,
        bus: u32,
        data: *mut c_void,
        bytes: *mut u32,
    ) -> i32;
    pub fn AudioUnitSetProperty(
        unit: Unit,
        id: u32,
        scope: u32,
        bus: u32,
        data: *const c_void,
        bytes: u32,
    ) -> i32;
    pub fn AudioUnitInitialize(unit: Unit) -> i32;
    pub fn AudioUnitUninitialize(unit: Unit) -> i32;
    pub fn AudioUnitReset(unit: Unit, scope: u32, element: u32) -> i32;
    pub fn AudioUnitRender(
        unit: Unit,
        flags: *mut u32,
        time: *const Time,
        output: u32,
        frames: u32,
        data: *mut List,
    ) -> i32;
    pub fn MusicDeviceMIDIEvent(
        unit: Unit,
        status: u32,
        first: u32,
        second: u32,
        offset: u32,
    ) -> i32;
    pub fn AudioUnitGetParameter(
        unit: Unit,
        id: u32,
        scope: u32,
        element: u32,
        out: *mut f32,
    ) -> i32;
    pub fn AudioUnitSetParameter(
        unit: Unit,
        id: u32,
        scope: u32,
        element: u32,
        value: f32,
        offset: u32,
    ) -> i32;
}

pub(super) fn status(code: i32, operation: &str) -> Result<(), String> {
    if code == 0 {
        Ok(())
    } else {
        Err(format!("Audio Unit {operation} failed (OSStatus {code})"))
    }
}

// These control-thread helpers are private to the SDK adapter. Only plain
// integer, Float64, Stream, Parameter and CF reference properties are read.
pub(super) fn get<T: Default + Copy>(
    unit: Unit,
    id: u32,
    scope: u32,
    bus: u32,
) -> Result<T, String> {
    let mut data = T::default();
    let mut bytes = size_of::<T>() as u32;
    // SAFETY: callers pair each property with its fixed SDK representation.
    let code =
        unsafe { AudioUnitGetProperty(unit, id, scope, bus, (&raw mut data).cast(), &mut bytes) };
    if code != 0 || bytes != size_of::<T>() as u32 {
        return Err(format!(
            "Invalid Audio Unit property {id} on {scope}/{bus} ({code}, {bytes} bytes)"
        ));
    }
    Ok(data)
}
pub(super) fn set<T>(unit: Unit, id: u32, scope: u32, bus: u32, data: &T) -> Result<(), String> {
    // SAFETY: each property setter copies its value. Callback contexts are
    // retained separately by the instance through disposal.
    let code = unsafe {
        AudioUnitSetProperty(
            unit,
            id,
            scope,
            bus,
            std::ptr::from_ref(data).cast(),
            size_of::<T>() as u32,
        )
    };
    if code != 0 {
        return Err(format!(
            "Cannot set Audio Unit property {id} on {scope}/{bus} ({code})"
        ));
    }
    Ok(())
}
pub(super) fn property(unit: Unit, id: u32) -> Result<Option<(u32, bool)>, String> {
    let (mut bytes, mut writable) = (0, 0);
    // SAFETY: global property info only writes two scalar values.
    let code = unsafe { AudioUnitGetPropertyInfo(unit, id, GLOBAL, 0, &mut bytes, &mut writable) };
    if code == INVALID_PROPERTY {
        return Ok(None);
    }
    status(code, "property query")?;
    Ok(Some((bytes, writable != 0)))
}
