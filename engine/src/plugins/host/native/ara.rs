//! Optional ABI 9 exports. A document has no ordinary VST3 creation path.
use super::{Bridge, CString, Device, GetProcAddress, Handle, Instance, Path, Snapshot, State};
use crate::{
    audio::media::ara::Reader,
    plugins::host::ara::{ARCHIVE_LIMIT, Opened},
};
use std::{
    ffi::c_char,
    mem::offset_of,
    panic::{AssertUnwindSafe, catch_unwind},
    ptr::{null, null_mut},
    sync::Arc,
};
use windows_sys::Win32::Foundation::HMODULE;

#[repr(C)]
struct Clip {
    source_id: *const c_char,
    modification_id: *const c_char,
    name: *const c_char,
    source_rate: f64,
    source_frames: i64,
    start_frame: i64,
    frame_count: i64,
    playback_start: f64,
    playback_duration: f64,
    channels: u32,
    reserved: u32,
    context: Handle,
    read: unsafe extern "C" fn(Handle, i64, u32, *mut f32) -> i32,
}

const _: () = assert!(
    size_of::<Clip>() == 96
        && offset_of!(Clip, source_rate) == 24
        && offset_of!(Clip, playback_start) == 56
        && offset_of!(Clip, channels) == 72
        && offset_of!(Clip, context) == 80
        && offset_of!(Clip, read) == 88
);

type Create = unsafe extern "C" fn(
    *const c_char,
    *const c_char,
    u32,
    u32,
    u32,
    State,
    State,
    *const Clip,
    State,
    *mut Handle,
) -> i32;
type Sink = unsafe extern "C" fn(Handle, State) -> i32;
type Archive = unsafe extern "C" fn(Handle, Handle, Sink) -> i32;

pub(super) struct Exports {
    create: Create,
    archive: Archive,
}

impl Exports {
    pub(super) unsafe fn resolve(dll: HMODULE) -> Option<Self> {
        // SAFETY: the trusted, ABI-checked bridge stays loaded for this process.
        // Probe is for discovery only. Create verifies the factory and binds
        // the required roles on the actual companion before any state restore.
        unsafe {
            GetProcAddress(dll, c"velto_vst3_ara_probe_v1".as_ptr().cast())?;
            let create = GetProcAddress(dll, c"velto_vst3_ara_create_v1".as_ptr().cast())?;
            let archive = GetProcAddress(dll, c"velto_vst3_ara_archive_v1".as_ptr().cast())?;
            Some(Self {
                create: std::mem::transmute::<_, Create>(create),
                archive: std::mem::transmute::<_, Archive>(archive),
            })
        }
    }
}

struct Input {
    reader: Arc<Reader>,
    frames: i64,
    channels: u32,
}

pub(super) struct Document {
    input: Arc<Input>,
    archive: Archive,
}

impl Document {
    pub(super) fn cancel(&self) {
        self.input.reader.cancel();
    }
}

unsafe extern "C" fn read(context: Handle, first: i64, frames: u32, out: *mut f32) -> i32 {
    if context.is_null() || out.is_null() || first < 0 || !(1..=4096).contains(&frames) {
        return -1;
    }
    let result = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: create and release bracket every concurrent, read-only
        // borrow of this stable allocation. Each reader supplies its own buffer.
        let input = unsafe { &*context.cast::<Input>() };
        if i64::from(frames) > input.frames - first {
            return false;
        }
        let len = (frames * input.channels) as usize;
        // SAFETY: ara.h promises frames * channels writable floats. The C++
        // scratch array may be uninitialized on its first use.
        let samples = unsafe {
            out.write_bytes(0, len);
            std::slice::from_raw_parts_mut(out, len)
        };
        input.reader.read(first, i64::from(frames), samples).is_ok()
    }));
    if matches!(result, Ok(true)) { 0 } else { -1 }
}

unsafe extern "C" fn copy_archive(context: Handle, state: State) -> i32 {
    if context.is_null() || state.data.is_null() || !(1..=ARCHIVE_LIMIT).contains(&state.size) {
        return -1;
    }
    let result = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: archive lends the bytes to one synchronous sink invocation.
        let dest = unsafe { &mut *context.cast::<Vec<u8>>() };
        if !dest.is_empty() || dest.try_reserve_exact(state.size as usize).is_err() {
            return false;
        }
        // SAFETY: the range is bounded and remains live until we return.
        dest.extend_from_slice(unsafe {
            std::slice::from_raw_parts(state.data, state.size as usize)
        });
        true
    }));
    if matches!(result, Ok(true)) { 0 } else { -1 }
}

pub(super) fn error(stage: &str, code: i32) -> String {
    let reason = match code {
        1 => "module load failed",
        2 => "processor creation failed",
        3 => "unsupported sample format",
        4 => "state restore or readback failed",
        5 => "component handler failed",
        6 | 11..=14 => "audio bus setup failed",
        7 => "activation failed",
        40 => "invalid clip or document",
        41 => "the ARA factory does not match this VST3 class",
        42 => "required ARA capabilities are unavailable",
        43 => "document initialization failed",
        44 => "required ARA roles could not be bound",
        45 => "document archive refused",
        46 => "source read failed",
        _ => "bridge call failed",
    };
    format!("ARA {stage} failed ({code}): {reason}.")
}

impl Bridge {
    pub(in super::super) fn create_ara(
        &self,
        binary: &Path,
        device: &Device,
        rate: u32,
        offline: bool,
        state: Option<&Snapshot>,
        opened: Opened,
    ) -> Result<Instance, String> {
        let exports = self.5.as_ref().ok_or("Missing ARA 2 bridge exports.")?;
        let file = CString::new(binary.to_str().ok_or("Non-Unicode VST3 path")?)
            .map_err(|e| e.to_string())?;
        let class = CString::new(device.class_id.as_str()).map_err(|e| e.to_string())?;
        let binding = opened.clip.binding;
        let source = CString::new(binding.source_id).map_err(|e| e.to_string())?;
        let modification = CString::new(binding.modification_id).map_err(|e| e.to_string())?;
        let name = opened
            .clip
            .name
            .map(CString::new)
            .transpose()
            .map_err(|e| e.to_string())?;
        let p = opened.clip.playback;
        let document = Document {
            input: Arc::new(Input {
                reader: opened.reader,
                frames: p.source_frames,
                channels: p.channels,
            }),
            archive: exports.archive,
        };
        let clip = Clip {
            source_id: source.as_ptr(),
            modification_id: modification.as_ptr(),
            name: name.as_ref().map_or(null(), |n| n.as_ptr()),
            source_rate: p.source_rate,
            source_frames: p.source_frames,
            start_frame: p.start_frame,
            frame_count: p.frame_count,
            playback_start: p.playback_start,
            playback_duration: p.playback_duration,
            channels: p.channels,
            reserved: 0,
            context: Arc::as_ptr(&document.input).cast_mut().cast(),
            read,
        };
        let mut ptr = null_mut();
        // SAFETY: strings and spans are borrowed only for create. The shared
        // input moves into the instance before the first status inspection.
        let code = unsafe {
            (exports.create)(
                file.as_ptr(),
                class.as_ptr(),
                rate,
                0,
                offline.into(),
                State::of(state.map(|s| &s.component)),
                State::of(state.and_then(|s| s.controller.as_ref())),
                &clip,
                State::of(opened.archive.as_ref()),
                &mut ptr,
            )
        };
        self.finish_create(device, offline, code, ptr, Some(document))
    }
}

impl Instance {
    pub(in super::super) fn has_document(&self) -> bool {
        self.document.is_some()
    }

    pub(in super::super) fn archive(&self) -> Result<Vec<u8>, String> {
        let document = self.document.as_ref().ok_or("Expected an ARA document.")?;
        let mut bytes = Vec::<u8>::new();
        // SAFETY: the STA owns this handle and holds the processing gate.
        let code = unsafe { (document.archive)(self.ptr, (&raw mut bytes).cast(), copy_archive) };
        if code != 0 || bytes.is_empty() {
            return Err(error("archive", code));
        }
        Ok(bytes)
    }
}
