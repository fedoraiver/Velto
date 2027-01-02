//! Two single-producer/single-consumer rings. Only the device callback and
//! its worker exchange frames. Control threads allocate and retire the mapping.
use crate::model::time_map::Ramp;
use std::{
    mem::offset_of,
    ptr::NonNull,
    sync::{
        Arc,
        atomic::{
            AtomicBool, AtomicU32, AtomicU64,
            Ordering::{Acquire, Relaxed, Release},
        },
    },
};
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod macos;
pub(crate) mod metering;
#[cfg(any(
    test,
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
pub(super) mod mpe;
mod notes;
pub(crate) use notes::{BATCH_NOTES, NoteDelay, NotePackets};
mod ring;
#[cfg(all(
    test,
    any(
        all(windows, target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64")
    )
))]
mod timing_tests;
pub(super) use ring::Layout;
use ring::Shared;
pub(crate) const FRAMES: usize = 128;
pub(crate) type Bus = [[f32; 2]; FRAMES];
pub(crate) const NOTES: usize = 256;
pub(crate) const POINTS: usize = 256;
pub(crate) const STAGES: usize = 16;

// Device::write can submit several graph blocks in a burst. Allow two
// blocks for submission and two more for worker scheduling at 48 kHz.
// Round up at higher rates without exceeding the original eight blocks.
// A larger device callback can still exhaust this allowance.
const MIN_PIPELINE_BLOCKS: usize = 4;
const MAX_PIPELINE_BLOCKS: usize = 8;
pub(super) fn live_pipeline_frames(rate: u32) -> usize {
    let blocks = (rate as usize).div_ceil(48_000 / MIN_PIPELINE_BLOCKS);
    blocks.clamp(MIN_PIPELINE_BLOCKS, MAX_PIPELINE_BLOCKS) * FRAMES
}

// A shorter presentation delay must not shrink the consecutive miss budget.
const LATE_FRAME_LIMIT: usize = 4096;

#[derive(Default)]
pub(crate) struct NoteOns {
    pub(crate) arrangement: u64,
    pub(crate) live: u64,
}

// Leave room for the longest pipeline of densely automated fragments, plus
// transport boundaries and an in-flight submission before the next read.
const SLOTS: usize = 256;
const _: () = assert!(SLOTS * super::Schedule::SAFE_FRAMES >= MAX_PIPELINE_BLOCKS * FRAMES * 2);

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct Note {
    pub quarter: f64,
    pub offset: u16,
    pub slot: u8,
    pub flags: u8,
    pub id: i32,
    pub key: u8,
    pub velocity: u8,
    pub channel: u8,
    pub kind: u8,
    pub bend: i16,
    pub pressure: u8,
    pub slide: u8,
}

impl Note {
    pub(crate) const OFF: u8 = 0;
    pub(crate) const ON: u8 = 1;
    pub(crate) const EXPRESSION: u8 = 2;
    pub(crate) const BEND: u8 = 1;
    pub(crate) const PRESSURE: u8 = 2;
    pub(crate) const SLIDE: u8 = 4;
    pub(crate) const AXES: u8 = Self::BEND | Self::PRESSURE | Self::SLIDE;
    // A shared instrument part cannot borrow another part's MIDI channel.
    pub(crate) const FIXED: u8 = 8;

    fn valid(self, frames: u32) -> bool {
        u32::from(self.offset) < frames
            && self.quarter.is_finite()
            && self.id >= 0
            && self.slot < 128
            && self.key < 128
            && self.channel < 16
            && self.velocity < 128
            && (-8192..=8191).contains(&self.bend)
            && self.pressure < 128
            && self.slide < 128
            && self.flags & !(Self::AXES | Self::FIXED) == 0
            && match self.kind {
                Self::OFF => self.flags == 0,
                Self::ON => true,
                Self::EXPRESSION => self.flags & Self::AXES != 0,
                _ => false,
            }
    }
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
}
const _: () = assert!(
    size_of::<Note>() == 24
        && align_of::<Note>() == 8
        && offset_of!(Note, quarter) == 0
        && offset_of!(Note, offset) == 8
        && offset_of!(Note, slot) == 10
        && offset_of!(Note, flags) == 11
        && offset_of!(Note, id) == 12
        && offset_of!(Note, key) == 16
        && offset_of!(Note, velocity) == 17
        && offset_of!(Note, channel) == 18
        && offset_of!(Note, kind) == 19
        && offset_of!(Note, bend) == 20
        && offset_of!(Note, pressure) == 22
        && offset_of!(Note, slide) == 23
        && size_of::<Point>() == 16
        && size_of::<Block>() == 12072
        && align_of::<Block>() == 8
        && offset_of!(Block, notes) == 4904
        && offset_of!(Block, samples) == 11048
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
    submitted: u64,
    // Rust-only timing for VST2 automation splits. The native bridge still
    // receives the ABI 9 Block and a separate borrowed array of buses.
    pub(crate) ramps: [Ramp; STAGES],
    pub(crate) block: Block,
    // Local storage only. The worker reads all inputs before reusing these
    // slots for outputs. Each direction has its own compact bus order.
    pub(crate) aux: Vec<Bus>,
    // Only the worker writes these fields. They never cross either ring.
    #[cfg(all(
        not(test),
        any(
            all(windows, target_arch = "x86_64"),
            all(target_os = "macos", target_arch = "aarch64")
        )
    ))]
    pub(super) timings: metering::PacketTimings,
}

// End the wire prefix at the last scalar, regardless of any local fields added later.
const PREFIX: usize = offset_of!(Packet, block) + size_of::<Block>();
const _: () = assert!(
    size_of::<Ramp>() == 32
        && size_of::<Bus>() == 1024
        && offset_of!(Packet, block) == 536
        && PREFIX == 12608
        && PREFIX == offset_of!(Packet, aux)
);

impl Packet {
    #[cfg(test)]
    pub(crate) fn allocate() -> Box<Self> {
        Self::with_aux(0).unwrap()
    }

    pub(crate) fn with_aux(count: usize) -> Result<Box<Self>, String> {
        Layout::new(count, 0)?;
        let mut aux = Vec::new();
        aux.try_reserve_exact(count)
            .map_err(|_| "Insufficient memory for plugin auxiliary buffers")?;
        aux.resize(count, [[0.; 2]; FRAMES]);
        // SAFETY: the prefix and local timings contain only numbers. Initialize
        // the Vec before treating the zeroed allocation as a Packet.
        unsafe {
            let raw = std::alloc::alloc_zeroed(std::alloc::Layout::new::<Self>()).cast::<Self>();
            if raw.is_null() {
                return Err("Insufficient memory for plugin packet".into());
            }
            std::ptr::addr_of_mut!((*raw).aux).write(aux);
            Ok(Box::from_raw(raw))
        }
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
            && b.notes[..b.count as usize]
                .iter()
                .all(|e| e.valid(b.frames))
    }

    fn matches_offline(&self, request: &Self, cancelled: &AtomicBool) -> bool {
        self.valid(request.generation)
            && self.plan == request.plan
            && self.block.continuous == request.block.continuous
            && self.block.frames == request.block.frames
            && !cancelled.load(Relaxed)
    }
}

#[test]
fn stereo_bus_metadata_rejects_cancelled_stale_and_invalid_replies() {
    let cancelled = AtomicBool::new(false);
    let mut request = Packet::with_aux(2).unwrap();
    let mut reply = Packet::with_aux(2).unwrap();
    for packet in [&mut request, &mut reply] {
        packet.generation = 7;
        packet.plan = 11;
        packet.block.continuous = 128;
        packet.block.frames = 5;
    }
    assert!(reply.matches_offline(&request, &cancelled));
    cancelled.store(true, Relaxed);
    assert!(!reply.matches_offline(&request, &cancelled));
    cancelled.store(false, Relaxed);
    for (generation, plan, start, frames) in [
        (6, 11, 128, 5),
        (7, 10, 128, 5),
        (7, 11, 127, 5),
        (7, 11, 128, 4),
        (7, 11, i64::MAX, 5),
    ] {
        reply.generation = generation;
        reply.plan = plan;
        reply.block.continuous = start;
        reply.block.frames = frames;
        assert!(!reply.matches_offline(&request, &cancelled));
    }
    reply.block.continuous = 128;
    reply.block.count = u32::MAX;
    assert!(!reply.matches_offline(&request, &cancelled));
    reply.block.count = 0;
    reply.block.points = 1;
    reply.block.changes[0].value = f64::NAN;
    assert!(!reply.matches_offline(&request, &cancelled));
}

pub(super) struct Mapping {
    ptr: NonNull<Shared>,
    layout: Layout,
    #[cfg(all(
        not(test),
        any(
            all(windows, target_arch = "x86_64"),
            all(target_os = "macos", target_arch = "aarch64")
        )
    ))]
    tick_rate: u64,
    #[cfg(all(windows, target_arch = "x86_64"))]
    _section: std::os::windows::io::OwnedHandle,
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    section: Option<std::fs::File>,
    pub(super) active: AtomicBool,
    pub(super) misses: AtomicU64,
    // Local generation totals. These counters are outside the worker ABI.
    pub(super) late_output_frames: AtomicU64,
    pub(super) queued_arrangement_note_ons: AtomicU64,
    pub(super) queued_live_note_ons: AtomicU64,
    serial: AtomicU64,
}

// SAFETY: process-shared fields use naturally aligned 64-bit atomics or slots
// exclusively transferred by the two rings. The last Arc unmaps the view.
unsafe impl Send for Mapping {}
unsafe impl Sync for Mapping {}

impl Mapping {
    #[cfg(all(windows, target_arch = "x86_64"))]
    pub(super) fn open(scope: &str, create: bool, layout: Layout) -> Result<Arc<Self>, String> {
        use windows_sys::Win32::{Foundation::*, System::Memory::*};
        let name: Vec<_> = format!("Local\\VeltoVST3_{scope}")
            .encode_utf16()
            .chain([0])
            .collect();
        let size = layout.bytes();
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
                return Err(format!(
                    "Cannot open {size} bytes of plugin shared memory: {}",
                    std::io::Error::last_os_error()
                ));
            }
            // The name must stay open until the child has mapped its view.
            let section = OwnedHandle::from_raw_handle(handle);
            let view = MapViewOfFile(handle, FILE_MAP_WRITE, 0, 0, size as usize);
            let ptr = NonNull::new(view.Value.cast::<Shared>()).ok_or_else(|| {
                format!(
                    "Cannot map {size} bytes of plugin shared memory: {}",
                    std::io::Error::last_os_error()
                )
            })?;
            if create {
                // Touch every ring page before the first real-time submission.
                std::ptr::write_bytes(ptr.as_ptr().cast::<u8>(), 0, size as usize)
            }
            (ptr, section)
        };
        let map = Self::from_view(ptr, layout, section);
        if create {
            map.data().publish(layout);
        } else if !map.data().matches(layout) {
            return Err("Incompatible plugin mapping strides".into());
        }
        Ok(map)
    }

    #[cfg(any(
        all(windows, target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64")
    ))]
    fn from_view(
        ptr: NonNull<Shared>,
        layout: Layout,
        #[cfg(windows)] section: std::os::windows::io::OwnedHandle,
        #[cfg(target_os = "macos")] section: Option<std::fs::File>,
    ) -> Arc<Self> {
        Arc::new(Self {
            ptr,
            layout,
            #[cfg(not(test))]
            tick_rate: metering::tick_rate(),
            #[cfg(windows)]
            _section: section,
            #[cfg(target_os = "macos")]
            section,
            active: AtomicBool::new(true),
            misses: AtomicU64::new(0),
            late_output_frames: AtomicU64::new(0),
            queued_arrangement_note_ons: AtomicU64::new(0),
            queued_live_note_ons: AtomicU64::new(0),
            serial: AtomicU64::new(1),
        })
    }

    fn data(&self) -> &Shared {
        // SAFETY: the only constructor maps the header and both rings. This
        // borrow keeps the mapping alive and covers only the atomic header.
        unsafe { self.ptr.as_ref() }
    }

    pub(super) fn healthy(&self) -> bool {
        self.active.load(Acquire) && self.data().fault.load(Acquire) == 0
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    pub(super) fn audio_started(&self) -> bool {
        // Plans start at one. Only the first actual exchange publishes a plan.
        self.data().plan.load(Acquire) != 0
    }

    pub(super) fn editor_signal(&self) -> &super::pointer::Signal {
        &self.data().editor
    }

    pub(super) fn fail(&self) {
        // Preserve an earlier processor failure until the control thread has
        // collected its reason. All nonzero codes immediately stop exchange.
        let _ = self.data().fault.compare_exchange(0, 1, Release, Relaxed);
    }

    #[cfg(any(
        all(windows, target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64")
    ))]
    pub(super) fn processor_failed(&self, index: usize) {
        let _ = self
            .data()
            .fault
            .compare_exchange(0, 2 + index as u32, Release, Relaxed);
    }

    #[cfg(any(
        all(windows, target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64")
    ))]
    pub(super) fn stop_request(&self) -> u64 {
        self.data().stop_sounds.load(Acquire)
    }

    #[cfg(any(
        all(windows, target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64")
    ))]
    pub(super) fn failed_processor(&self) -> Option<usize> {
        let index = self.data().fault.load(Acquire).checked_sub(2)? as usize;
        (index < STAGES).then_some(index)
    }

    pub(super) fn endpoint(
        self: &Arc<Self>,
        generation: u64,
        instrument: bool,
    ) -> Result<Endpoint, String> {
        Ok(Endpoint {
            schedule: Default::default(),
            offline: None,
            map: self.clone(),
            generation,
            instrument,
            plan: self.serial.fetch_add(1, Relaxed),
            position: 0,
            request: self.layout.packet()?,
            reply: self.layout.packet()?,
            pending: false,
            late: 0,
        })
    }

    #[cfg(any(
        all(windows, target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64")
    ))]
    pub(super) fn consume(
        &self,
        generation: u64,
        packet: &mut Packet,
        mut run: impl FnMut(&mut Packet) -> bool,
    ) -> bool {
        if !self.inputs().pop(packet) {
            return false;
        }
        #[cfg(not(test))]
        packet.timings.begin(packet.submitted, self.tick_rate);
        if packet.plan != self.data().plan.load(Acquire) {
            return true;
        }
        if !packet.valid(generation) {
            self.fail();
            return true;
        }
        #[cfg(not(test))]
        let frames = packet.block.frames;
        if !run(packet) {
            self.fail();
        } else if packet.plan != self.data().plan.load(Acquire) {
            // A stop or plan replacement raced the processor call.
            return true;
        } else if !self.outputs().push(packet) {
            self.fail();
        } else {
            #[cfg(not(test))]
            self.data()
                .processing
                .record(generation, frames, packet.timings.values());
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
    /// Invalidate this group's pipeline even if no further audio is submitted.
    /// Only the live callback publishes plans. The independent reset request
    /// also survives a graph swap before the worker next gets to run.
    pub(crate) fn stop_sounds(&mut self) {
        self.pending = false;
        self.late = 0;
        self.position = 0;
        self.plan = self.map.serial.fetch_add(1, Relaxed);
        let shared = self.map.data();
        // Keep zero until the first exchange. The Windows startup watchdog
        // uses this to distinguish audio work from an idle editor.
        if shared.plan.load(Acquire) != 0 {
            shared.plan.store(self.plan, Release);
        }
        shared.stop_sounds.store(self.plan, Release);
        self.map.outputs().discard();
    }

    // Only private audio planes. Each worker's shared rings are charged
    // separately, once per generation, regardless of the number of inserts.
    pub(crate) fn buffer_bytes(&self) -> usize {
        [&self.request, &self.reply]
            .into_iter()
            .map(|packet| size_of::<Bus>() + std::mem::size_of_val(packet.aux.as_slice()))
            .sum()
    }

    pub(crate) fn fail(&self) {
        self.map.fail()
    }

    pub(crate) fn matches_buses(&self, inputs: usize, outputs: usize) -> bool {
        self.map.layout.matches(inputs, outputs)
    }

    pub(crate) fn begin(&mut self) -> (&mut Packet, &super::Schedule) {
        let packet = self.request.as_mut();
        // SAFETY: all prefix fields are numeric. The graph overwrites each
        // input plane, including its unused tail. Output-only slots stay local.
        unsafe {
            std::ptr::write_bytes(std::ptr::from_mut(packet).cast::<u8>(), 0, PREFIX);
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
        if self.offline.as_ref().is_some_and(|flag| flag.load(Relaxed)) {
            self.fail();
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
        let start = self.position - self.schedule.pipeline_frames as i64;
        self.position += out.len() as i64;
        let stop = start + out.len() as i64;
        #[cfg(all(
            not(test),
            any(
                all(windows, target_arch = "x86_64"),
                all(target_os = "macos", target_arch = "aarch64")
            )
        ))]
        {
            self.request.submitted = metering::ticks();
        }
        if !self.map.inputs().push(&self.request) {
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
                if self.map.outputs().pop(&mut self.reply) {
                    let p = &self.reply;
                    if self.map.healthy()
                        && p.matches_offline(&self.request, cancelled)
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
            if !self.pending && !self.map.outputs().pop(&mut self.reply) {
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
            if self.late >= LATE_FRAME_LIMIT {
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
        // Validate every consumed plane before publishing any part of the reply.
        if start > FRAMES
            || main.len() > FRAMES - start
            || offset > FRAMES
            || main.len() > FRAMES - offset
            || aux.len() > self.aux.len()
        {
            return false;
        }
        let returns = self.aux[..aux.len()].iter();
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
