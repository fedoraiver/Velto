//! Two single-producer/single-consumer rings. Only the device callback and
//! its worker exchange frames. Control threads allocate and retire the mapping.
use crate::model::{
    routing::{AUX_INPUT_BUSES, AUX_OUTPUT_BUSES, VST3_AUX_OUTPUT_BUSES},
    time_map::Ramp,
};
use std::{
    cell::UnsafeCell,
    mem::{MaybeUninit, offset_of},
    sync::{
        Arc,
        atomic::{
            AtomicBool, AtomicU32, AtomicU64,
            Ordering::{Acquire, Relaxed, Release},
        },
    },
};
pub(crate) const FRAMES: usize = 128;
pub(crate) type Bus = [[f32; 2]; FRAMES];
pub(crate) const NOTES: usize = 256;
pub(crate) const POINTS: usize = 256;
pub(crate) const STAGES: usize = 16;
pub(super) const LEAD: usize = 1024;

#[derive(Default)]
pub(crate) struct NoteOns {
    pub(crate) arrangement: u64,
    pub(crate) live: u64,
}

// Leave room for a full lead of densely automated fragments, plus
// transport boundaries and an in-flight submission before the next read.
const SLOTS: usize = 256;
const _: () = assert!(SLOTS * super::Schedule::SAFE_FRAMES >= LEAD * 2);

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct Note {
    pub quarter: f64,
    pub offset: u32,
    pub id: i32,
    pub key: u8,
    pub velocity: u8,
    pub channel: u8,
    pub on: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct Context {
    pub project: i64,
    pub tempo: f64,
    pub quarter: f64,
    pub bar: f64,
    pub numerator: u32,
    pub denominator: u32,
    pub playing: u32,
    pub bar_number: i32,
}
const _: () = assert!(size_of::<Context>() == 48 && offset_of!(Context, bar_number) == 44);

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Point {
    pub id: u32,
    pub offset: u16,
    pub stage: u16,
    pub value: f64,
}

#[repr(C)]
pub(crate) struct Block {
    pub continuous: i64,
    pub cycle_start: f64,
    pub cycle_end: f64,
    pub cycling: u32,
    pub frames: u32,
    pub count: u32,
    pub points: u32,
    pub contexts: [Context; STAGES],
    pub changes: [Point; POINTS],
    pub notes: [Note; NOTES],
    pub samples: [[f32; 2]; FRAMES],
    // Shared storage for sidechains on submission and returns on response.
    // The length and offsets here are part of the native VST3 ABI.
    pub aux: [Bus; VST3_AUX_OUTPUT_BUSES],
}
const _: () = assert!(
    size_of::<Note>() == 24
        && size_of::<Point>() == 16
        && size_of::<Block>() == 27432
        && offset_of!(Block, samples) == 11048
        && offset_of!(Block, aux) == 12072
);

impl Default for Block {
    fn default() -> Self {
        // SAFETY: the ABI contains only integer and floating point scalars.
        unsafe { std::mem::zeroed() }
    }
}

#[repr(C)]
pub(crate) struct Packet {
    generation: u64,
    plan: u64,
    // Rust-only timing for VST2 automation splits. The native bridge still
    // receives just the ABI 7 Block, including the original stage contexts.
    pub(crate) ramps: [Ramp; STAGES],
    pub(crate) block: Block,
    // Extra VST2 returns travel in the private packet, outside the VST3 ABI.
    pub(crate) extra_outputs: [Bus; AUX_OUTPUT_BUSES - VST3_AUX_OUTPUT_BUSES],
}

impl Packet {
    pub(crate) fn allocate() -> Box<Self> {
        // SAFETY: all fields are numeric. Allocate directly on the heap so
        // engine and worker stacks never need a packet-sized temporary.
        unsafe { Box::<Self>::new_zeroed().assume_init() }
    }

    fn valid(&self, generation: u64) -> bool {
        let b = &self.block;
        self.generation == generation
            && b.continuous >= 0
            && b.continuous <= i64::MAX - FRAMES as i64
            && (1..=FRAMES as u32).contains(&b.frames)
            && b.count <= NOTES as u32
            && b.points <= POINTS as u32
            && b.changes[..b.points as usize].iter().all(|e| {
                u32::from(e.offset) < b.frames
                    && usize::from(e.stage) < STAGES
                    && e.id != u32::MAX
                    && (0.0..=1.0).contains(&e.value)
            })
            && b.notes[..b.count as usize].iter().all(|e| {
                e.offset < b.frames
                    && e.quarter.is_finite()
                    && e.on <= 1
                    && e.key < 128
                    && e.channel < 16
                    && e.velocity < 128
            })
    }
}

// The request ends after the last possible sidechain. Only the response
// needs all returns. Both sizes are local constants, never wire data.
const INPUT_BYTES: usize = offset_of!(Packet, block.aux) + AUX_INPUT_BUSES * size_of::<Bus>();
const OUTPUT_BYTES: usize = size_of::<Packet>();
const _: () = assert!(
    size_of::<Ramp>() == 32
        && offset_of!(Packet, block) == 528
        && AUX_INPUT_BUSES <= VST3_AUX_OUTPUT_BUSES
        && INPUT_BYTES == 19768
        && OUTPUT_BYTES == 28984
);

#[test]
fn stereo_bus_metadata_keeps_the_last_sidechain_and_return_in_their_packets() {
    // Check only storage and offsets, without submitting a block to a worker.
    let p = Packet::allocate();
    let base = std::ptr::from_ref(&*p).addr();
    let end = |bus: &Bus| std::ptr::from_ref(bus).addr() - base + size_of::<Bus>();
    assert_eq!(end(&p.block.aux[6]), INPUT_BYTES);
    assert_eq!(end(&p.block.aux[14]), offset_of!(Packet, extra_outputs));
    assert_eq!(end(&p.extra_outputs[0]), OUTPUT_BYTES);
    assert_eq!(p.block.aux.len() + p.extra_outputs.len(), AUX_OUTPUT_BUSES);
}

#[repr(C, align(64))]
struct Ring<const BYTES: usize> {
    write: AtomicU32,
    read: AtomicU32,
    slots: [UnsafeCell<[MaybeUninit<u8>; BYTES]>; SLOTS],
}

impl<const BYTES: usize> Ring<BYTES> {
    fn push(&self, p: &Packet) -> bool {
        const { assert!(BYTES <= size_of::<Packet>()) };
        let w = self.write.load(Relaxed);
        if w.wrapping_sub(self.read.load(Acquire)) >= SLOTS as u32 {
            return false;
        }
        // SAFETY: the sole producer owns this slot until the release store.
        // The fixed byte copy preserves any padding in the C layout.
        unsafe {
            std::ptr::copy_nonoverlapping(
                std::ptr::from_ref(p).cast::<MaybeUninit<u8>>(),
                self.slots[w as usize % SLOTS].get().cast(),
                BYTES,
            );
        }
        self.write.store(w.wrapping_add(1), Release);
        true
    }

    fn pop(&self, packet: &mut Packet) -> bool {
        const { assert!(BYTES <= size_of::<Packet>()) };
        let r = self.read.load(Relaxed);
        let n = self.write.load(Acquire).wrapping_sub(r);
        if n == 0 || n > SLOTS as u32 {
            return false;
        }
        // SAFETY: only this consumer can return the acquired slot. Copy the
        // fixed prefix into initialized local storage before validating any
        // external counts. No input can address the output-only suffix.
        unsafe {
            std::ptr::copy_nonoverlapping(
                self.slots[r as usize % SLOTS]
                    .get()
                    .cast::<MaybeUninit<u8>>(),
                std::ptr::from_mut(packet).cast(),
                BYTES,
            );
        }
        self.read.store(r.wrapping_add(1), Release);
        true
    }
}

#[repr(C)]
struct Shared {
    inputs: Ring<INPUT_BYTES>,
    outputs: Ring<OUTPUT_BYTES>,
    plan: AtomicU64,
    fault: AtomicU32,
    editor: super::pointer::Signal,
}

pub(super) struct Mapping {
    #[cfg(all(windows, target_arch = "x86_64"))]
    ptr: std::ptr::NonNull<Shared>,
    #[cfg(all(windows, target_arch = "x86_64"))]
    _section: std::os::windows::io::OwnedHandle,
    pub(super) active: AtomicBool,
    pub(super) misses: AtomicU64,
    // Local generation totals. These counters are outside the worker ABI.
    pub(super) late_output_frames: AtomicU64,
    pub(super) queued_arrangement_note_ons: AtomicU64,
    pub(super) queued_live_note_ons: AtomicU64,
    serial: AtomicU64,
}

// SAFETY: process-shared fields use naturally aligned x64 atomics or slots
// exclusively transferred by the two rings. The last Arc unmaps the view.
unsafe impl Send for Mapping {}
unsafe impl Sync for Mapping {}

impl Mapping {
    pub(super) const BYTES: u32 = {
        assert!(size_of::<Shared>() <= u32::MAX as usize);
        size_of::<Shared>() as u32
    };

    #[cfg(all(windows, target_arch = "x86_64"))]
    pub(super) fn open(scope: &str, create: bool) -> Result<Arc<Self>, String> {
        use windows_sys::Win32::{Foundation::*, System::Memory::*};
        let name: Vec<_> = format!("Local\\VeltoVST3_{scope}")
            .encode_utf16()
            .chain([0])
            .collect();
        let size = Self::BYTES;
        // SAFETY: a new page-file mapping is zero-filled (empty rings), page
        // aligned and is never reopened for another endpoint or generation.
        let (ptr, section) = unsafe {
            use std::os::windows::io::{FromRawHandle, OwnedHandle};
            let handle = if create {
                let h = CreateFileMappingW(
                    INVALID_HANDLE_VALUE,
                    std::ptr::null(),
                    PAGE_READWRITE,
                    0,
                    size,
                    name.as_ptr(),
                );
                if !h.is_null() && GetLastError() == ERROR_ALREADY_EXISTS {
                    CloseHandle(h);
                    return Err("Duplicate plugin mapping".into());
                }
                h
            } else {
                OpenFileMappingW(FILE_MAP_WRITE, 0, name.as_ptr())
            };
            if handle.is_null() {
                return Err(std::io::Error::last_os_error().to_string());
            }
            // The name must stay open until the child has mapped its view.
            let section = OwnedHandle::from_raw_handle(handle);
            let view = MapViewOfFile(handle, FILE_MAP_WRITE, 0, 0, size as usize);
            let ptr = std::ptr::NonNull::new(view.Value.cast::<Shared>())
                .ok_or("Cannot map plugin buffers")?;
            if create {
                std::ptr::write_bytes(ptr.as_ptr(), 0, 1)
            }
            (ptr, section)
        };
        Ok(Arc::new(Self {
            ptr,
            _section: section,
            active: AtomicBool::new(true),
            misses: AtomicU64::new(0),
            late_output_frames: AtomicU64::new(0),
            queued_arrangement_note_ons: AtomicU64::new(0),
            queued_live_note_ons: AtomicU64::new(0),
            serial: AtomicU64::new(1),
        }))
    }

    fn data(&self) -> &Shared {
        #[cfg(all(windows, target_arch = "x86_64"))]
        // SAFETY: this borrow keeps the mapping alive.
        unsafe {
            self.ptr.as_ref()
        }
        #[cfg(not(all(windows, target_arch = "x86_64")))]
        unreachable!("Plugin mappings require Windows x64")
    }

    pub(super) fn healthy(&self) -> bool {
        self.active.load(Acquire) && self.data().fault.load(Acquire) == 0
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    pub(super) fn pending_input(&self) -> bool {
        let ring = &self.data().inputs;
        ring.read.load(Acquire) != ring.write.load(Acquire)
    }

    pub(super) fn editor_signal(&self) -> &super::pointer::Signal {
        &self.data().editor
    }

    pub(super) fn fail(&self) {
        // Preserve an earlier processor failure until the control thread has
        // collected its reason. All nonzero codes immediately stop exchange.
        let _ = self.data().fault.compare_exchange(0, 1, Release, Relaxed);
    }

    #[cfg(all(windows, target_arch = "x86_64", not(test)))]
    pub(super) fn processor_failed(&self, index: usize) {
        let _ = self
            .data()
            .fault
            .compare_exchange(0, 2 + index as u32, Release, Relaxed);
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    pub(super) fn failed_processor(&self) -> Option<usize> {
        let index = self.data().fault.load(Acquire).checked_sub(2)? as usize;
        (index < STAGES).then_some(index)
    }

    pub(super) fn endpoint(self: &Arc<Self>, generation: u64, instrument: bool) -> Endpoint {
        Endpoint {
            schedule: Default::default(),
            offline: None,
            map: self.clone(),
            generation,
            instrument,
            plan: self.serial.fetch_add(1, Relaxed),
            position: 0,
            request: Packet::allocate(),
            reply: Packet::allocate(),
            pending: false,
            late: 0,
        }
    }

    #[cfg(all(windows, target_arch = "x86_64", not(test)))]
    pub(super) fn consume(
        &self,
        generation: u64,
        packet: &mut Packet,
        mut run: impl FnMut(&mut Packet) -> bool,
    ) -> bool {
        if !self.data().inputs.pop(packet) {
            return false;
        }
        if packet.plan != self.data().plan.load(Acquire) {
            return true;
        }
        if !packet.valid(generation) || !run(packet) || !self.data().outputs.push(packet) {
            self.fail();
        }
        true
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
impl Drop for Mapping {
    fn drop(&mut self) {
        use windows_sys::Win32::System::Memory::*;
        // SAFETY: no plan or processing thread retains this mapping.
        unsafe {
            UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                Value: self.ptr.as_ptr().cast(),
            });
        }
    }
}

pub(crate) struct Endpoint {
    pub(crate) schedule: super::Schedule,
    pub(super) offline: Option<Arc<AtomicBool>>,
    map: Arc<Mapping>,
    generation: u64,
    plan: u64,
    position: i64,
    request: Box<Packet>,
    reply: Box<Packet>,
    pending: bool,
    late: usize,
    pub(crate) instrument: bool,
}

impl Endpoint {
    pub(crate) fn fail(&self) {
        self.map.fail()
    }

    pub(crate) fn begin(&mut self) -> (&mut Packet, &super::Schedule) {
        let packet = self.request.as_mut();
        // SAFETY: numeric fields accept all-zero bits. The request's output-only
        // suffix is never transmitted and remains zero for the endpoint lifetime.
        unsafe {
            std::ptr::write_bytes(std::ptr::from_mut(packet).cast::<u8>(), 0, INPUT_BYTES);
        }
        (packet, &self.schedule)
    }

    /// The caller has already supplied aligned dry frames or silence. Read
    /// only the due range, even when request and response fragments differ.
    pub(crate) fn exchange(
        &mut self,
        out: &mut [[f32; 2]],
        aux: &mut [Bus],
        offset: usize,
        ons: NoteOns,
    ) {
        if !self.map.healthy() {
            return;
        }
        self.request.generation = self.generation;
        self.request.plan = self.plan;
        self.request.block.frames = out.len() as u32;
        self.request.block.continuous = self.position;
        // Publish only from the active reader at a plan boundary. Preparing
        // another graph on the control thread cannot invalidate this one.
        if self.position == 0 {
            self.map.data().plan.store(self.plan, Release);
        }
        let start = self.position
            - if self.offline.is_some() {
                0
            } else {
                LEAD as i64
            };
        self.position += out.len() as i64;
        let stop = start + out.len() as i64;
        if !self.map.data().inputs.push(&self.request) {
            // Losing a request may lose a release. Retire this generation.
            self.map.misses.fetch_add(1, Relaxed);
            self.fail();
            return;
        }
        if ons.arrangement != 0 {
            self.map
                .queued_arrangement_note_ons
                .fetch_add(ons.arrangement, Relaxed);
        }
        if ons.live != 0 {
            self.map.queued_live_note_ons.fetch_add(ons.live, Relaxed);
        }
        if let Some(cancelled) = &self.offline {
            // Only a private export worker can construct this endpoint.
            // Exactly one request is outstanding. No dry fallback is publishable.
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
            while self.map.healthy()
                && !cancelled.load(Relaxed)
                && std::time::Instant::now() < deadline
            {
                if self.map.data().outputs.pop(&mut self.reply) {
                    let p = &self.reply;
                    if p.valid(self.generation)
                        && p.plan == self.plan
                        && p.block.continuous == start
                        && p.block.frames as usize == out.len()
                        && p.copy_outputs(0, out, aux, offset)
                    {
                        return;
                    }
                    break;
                }
                std::thread::sleep(std::time::Duration::from_micros(150));
            }
            self.fail();
            return;
        }
        let mut cursor = start.max(0);
        for _ in 0..SLOTS {
            if cursor >= stop && self.pending {
                break;
            }
            if !self.pending && !self.map.data().outputs.pop(&mut self.reply) {
                break;
            }
            self.pending = false;
            let p = &self.reply;
            if !p.valid(self.generation) {
                self.fail();
                return;
            }
            if p.plan != self.plan {
                continue;
            }
            let begin = p.block.continuous;
            let end = begin + i64::from(p.block.frames);
            if end > self.position {
                self.fail();
                return;
            }
            if end <= cursor {
                continue;
            }
            if cursor >= stop || begin > cursor {
                self.pending = true;
                break;
            }
            let until = stop.min(end);
            let at = (cursor - start) as usize;
            if !self.map.healthy()
                || !p.copy_outputs(
                    (cursor - begin) as usize,
                    &mut out[at..(until - start) as usize],
                    aux,
                    offset + at,
                )
            {
                self.fail();
                return;
            }
            cursor = until;
            if end > stop {
                self.pending = true;
                break;
            }
        }
        if cursor < stop {
            self.map.misses.fetch_add(1, Relaxed);
            self.map
                .late_output_frames
                .fetch_add((stop - cursor) as u64, Relaxed);
            self.late += (stop - cursor) as usize;
            if self.late >= LEAD * 4 {
                self.fail()
            }
        } else {
            self.late = 0
        }
    }
}

impl Packet {
    fn copy_outputs(
        &self,
        start: usize,
        main: &mut [[f32; 2]],
        aux: &mut [Bus],
        offset: usize,
    ) -> bool {
        // Ordinary chains and CLAP return only the main bus. Inspect only
        // the ranges this graph will consume, including gaps in sparse taps.
        if aux.len() > AUX_OUTPUT_BUSES {
            return false;
        }
        let returns = self
            .block
            .aux
            .iter()
            .chain(&self.extra_outputs)
            .take(aux.len());
        let range = start..start + main.len();
        if std::iter::once(&self.block.samples)
            .chain(returns.clone())
            .any(|bus| bus[range.clone()].iter().flatten().any(|s| !s.is_finite()))
        {
            return false;
        }
        main.copy_from_slice(&self.block.samples[range.clone()]);
        for (from, to) in returns.zip(aux) {
            to[offset..offset + main.len()].copy_from_slice(&from[range.clone()]);
        }
        true
    }
}
