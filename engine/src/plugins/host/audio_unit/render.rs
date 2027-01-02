//! The worker serializes render, reset, restore and disposal. No pointer to
//! the engine's packet or shared mapping is ever lent to an Audio Unit.
use super::{Buses, abi::*, parameters::Range};
use crate::plugins::host::shared::{Block, FRAMES, POINTS, Packet, mpe};
use std::{
    ffi::c_void,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

type Planes = [[f32; FRAMES]; 2];

#[repr(align(16))]
struct Aligned(Planes);

struct Input {
    channels: u32,
    data: Planes,
    scratch: Aligned,
}

#[derive(Default)]
struct Window {
    time: i64,
    start: usize,
    len: usize,
    inputs: Vec<Input>,
}

#[derive(Default)]
pub(super) struct Inputs {
    // Nonblocking even for an unexpected reentrant pull. The owner retains
    // this allocation past uninitialize and AudioComponentInstanceDispose.
    window: Mutex<Window>,
    failed: AtomicBool,
}

impl Inputs {
    pub(super) fn new(channels: &[u32]) -> Arc<Self> {
        let inputs = channels
            .iter()
            .map(|&channels| Input {
                channels,
                data: [[0.; FRAMES]; 2],
                scratch: Aligned([[0.; FRAMES]; 2]),
            })
            .collect();
        Arc::new(Self {
            window: Mutex::new(Window {
                inputs,
                ..Default::default()
            }),
            ..Default::default()
        })
    }

    pub(super) fn callback(self: &Arc<Self>) -> Callback {
        Callback {
            pull,
            context: Arc::as_ptr(self).cast_mut().cast(),
        }
    }

    pub(super) fn ready(&self) -> bool {
        !self.failed.load(Ordering::Acquire)
    }

    fn fail(&self) -> bool {
        self.failed.store(true, Ordering::Release);
        false
    }

    fn prepare(&self, packet: &Packet, buses: &Buses, instrument: bool) -> bool {
        let Ok(mut w) = self.window.try_lock() else {
            return false;
        };
        w.len = 0;
        let n = packet.block.frames as usize;
        for (index, port) in w.inputs.iter_mut().enumerate() {
            let source = if instrument {
                None
            } else if index == 0 {
                Some(&packet.block.samples)
            } else {
                buses
                    .inputs
                    .binary_search(&(index as u32))
                    .ok()
                    .map(|slot| &packet.aux[slot])
            };
            for i in 0..n {
                let [l, r] = source.map_or([0.; 2], |s| s[i]);
                port.data[0][i] = if port.channels == 1 {
                    l * 0.5 + r * 0.5
                } else {
                    l
                };
                port.data[1][i] = r;
            }
        }
        true
    }
}

unsafe extern "C" fn pull(
    context: *mut c_void,
    _: *mut u32,
    time: *const Time,
    bus: u32,
    frames: u32,
    list: *mut List,
) -> i32 {
    if context.is_null() {
        return -50;
    }
    // SAFETY: the registered Arc remains live through component disposal.
    let inputs = unsafe { &*context.cast::<Inputs>() };
    let fail = || {
        inputs.fail();
        -50
    };
    if time.is_null() || list.is_null() || frames == 0 {
        return fail();
    }
    let Ok(mut w) = inputs.window.try_lock() else {
        return fail();
    };
    // SAFETY: the Audio Unit supplies a timestamp and a flexible list with
    // count entries. Never form a two-buffer reference to a mono list.
    unsafe {
        let delta = (*time).sample - w.time as f64;
        if (*time).flags & 1 == 0
            || delta.fract() != 0.
            || delta < 0.
            || delta + f64::from(frames) > w.len as f64
        {
            return fail();
        }
        let offset = w.start + delta as usize;
        let Some(port) = w.inputs.get_mut(bus as usize) else {
            return fail();
        };
        if (*list).count != port.channels || !(1..=2).contains(&port.channels) {
            return fail();
        }
        let buffers = (&raw mut (*list).buffers).cast::<Buffer>();
        for i in 0..port.channels as usize {
            let dst = &mut *buffers.add(i);
            if dst.channels != 1 || (!dst.data.is_null() && dst.bytes < frames * 4) {
                return fail();
            }
            let src = port.data[i].as_mut_ptr().add(offset);
            if dst.data.is_null() {
                dst.data = port.scratch.0[i].as_mut_ptr();
            }
            if !dst.data.is_aligned() {
                return fail();
            }
            std::ptr::copy(src, dst.data, frames as usize);
            dst.bytes = frames * 4;
        }
    }
    0
}

trait Backend {
    fn midi(&self, data: [u8; 3], offset: u32) -> bool;
    fn parameter(&self, id: u32, value: f32) -> bool;
    fn render(&self, time: &Time, bus: u32, n: u32, list: &mut List) -> Option<u32>;
    fn reset(&self) -> bool;
}

impl Backend for Unit {
    fn midi(&self, [status, a, b]: [u8; 3], offset: u32) -> bool {
        // SAFETY: the unit advertises MusicDeviceMIDIEvent and the packet is validated.
        unsafe { MusicDeviceMIDIEvent(*self, status.into(), a.into(), b.into(), offset) == 0 }
    }
    fn parameter(&self, id: u32, value: f32) -> bool {
        // SAFETY: issued at the segment boundary for a checked writable global ID.
        unsafe { AudioUnitSetParameter(*self, id, GLOBAL, 0, value, 0) == 0 }
    }
    fn render(&self, time: &Time, bus: u32, n: u32, list: &mut List) -> Option<u32> {
        let mut flags = 0;
        // SAFETY: the caller supplies live planar storage for this segment.
        (unsafe { AudioUnitRender(*self, &mut flags, time, bus, n, list) } == 0).then_some(flags)
    }
    fn reset(&self) -> bool {
        // SAFETY: only the isolated worker calls reset under its processor gate.
        unsafe { AudioUnitReset(*self, GLOBAL, 0) == 0 }
    }
}

#[derive(Default)]
struct Edit {
    offset: usize,
    order: usize,
    id: u32,
    value: f32,
}

pub(in super::super) struct Processor {
    unit: Unit,
    stage: usize,
    instrument: bool,
    midi: bool,
    inputs: Arc<Inputs>,
    buses: Buses,
    outputs: Vec<u32>,
    planes: Box<Aligned>,
    members: mpe::Members,
    ranges: Vec<Range>,
    edits: Vec<Edit>,
    next: Option<i64>,
}

// SAFETY: only the scoped processing thread borrows the raw unit. It joins
// before the owning instance is dropped and uses the same gate as state I/O.
unsafe impl Send for Processor {}

impl Processor {
    pub(super) fn new(
        unit: Unit,
        stage: usize,
        instrument: bool,
        midi: bool,
        inputs: Arc<Inputs>,
        buses: Buses,
        outputs: Vec<u32>,
        ranges: Vec<Range>,
    ) -> Self {
        Self {
            unit,
            stage,
            instrument,
            midi,
            inputs,
            buses,
            outputs,
            planes: Box::new(Aligned([[0.; FRAMES]; 2])),
            members: Default::default(),
            ranges,
            edits: Vec::with_capacity(POINTS),
            next: None,
        }
    }

    pub(in super::super) fn ready(&self) -> bool {
        self.inputs.ready()
    }

    fn silence(&mut self, backend: &impl Backend) {
        let mut ok = true;
        if self.midi {
            self.members.reset(|data| ok &= backend.midi(data, 0));
            for channel in 0..16 {
                // Release sustain, sostenuto, held notes and sounding tails.
                for cc in [64, 66, 123, 120] {
                    ok &= backend.midi([0xb0 | channel, cc, 0], 0);
                }
            }
        }
        ok &= backend.reset();
        self.next = None;
        if !ok {
            self.inputs.fail();
        }
    }

    pub(in super::super) fn stop_sounds(&mut self) {
        if self.ready() {
            let unit = self.unit;
            self.silence(&unit);
        }
    }
    pub(in super::super) fn stop(&mut self) {
        if self.next.is_some() {
            self.stop_sounds();
        }
    }

    fn collect(&mut self, block: &Block) -> bool {
        self.edits.clear();
        let Some(points) = block.changes.get(..block.points as usize) else {
            return false;
        };
        for (order, p) in points.iter().enumerate() {
            if usize::from(p.stage) != self.stage {
                continue;
            }
            let Ok(index) = self.ranges.binary_search_by_key(&p.id, |r| r.id) else {
                return false;
            };
            let Some(value) = self.ranges[index].plain(p.value) else {
                return false;
            };
            if u32::from(p.offset) >= block.frames {
                return false;
            }
            self.edits.push(Edit {
                offset: usize::from(p.offset),
                order,
                id: p.id,
                value,
            });
        }
        self.edits.sort_unstable_by_key(|e| (e.offset, e.order));
        true
    }

    pub(in super::super) fn process(&mut self, packet: &mut Packet) -> bool {
        let unit = self.unit;
        self.run(packet, &unit)
    }

    fn run(&mut self, packet: &mut Packet, backend: &impl Backend) -> bool {
        let block = &packet.block;
        let continuous = block.continuous;
        let n = block.frames as usize;
        if !self.ready()
            || !(1..=FRAMES).contains(&n)
            || block.continuous < 0
            || block.continuous > i64::MAX - n as i64
            || packet.aux.len() != self.buses.inputs.len().max(self.buses.outputs.len())
            || !self.collect(block)
            || !self.inputs.prepare(packet, &self.buses, self.instrument)
        {
            return self.inputs.fail();
        }
        let Some(notes) = packet.block.notes.get(..block.count as usize) else {
            return self.inputs.fail();
        };
        if self.midi
            && (!notes.is_sorted_by_key(|e| e.offset)
                || notes.iter().any(|e| usize::from(e.offset) >= n))
        {
            return self.inputs.fail();
        }
        if self.next.is_some_and(|t| t != block.continuous) {
            self.silence(backend);
            if !self.ready() {
                return false;
            }
        }

        let (mut start, mut edit, mut note) = (0, 0, 0);
        while start < n {
            // AudioUnitSetParameter's offset is not a scheduling guarantee.
            // Render up to the next change, then apply all edits at frame zero.
            while let Some(e) = self.edits.get(edit).filter(|e| e.offset == start) {
                if !backend.parameter(e.id, e.value) {
                    return self.inputs.fail();
                }
                edit += 1;
            }
            let end = self.edits.get(edit).map_or(n, |e| e.offset);
            if self.midi {
                let last = note + notes[note..].partition_point(|e| usize::from(e.offset) < end);
                let mut ok = true;
                if !self.members.send(&notes[note..last], |offset, data| {
                    ok &= backend.midi(data, u32::from(offset) - start as u32);
                }) || !ok
                {
                    return self.inputs.fail();
                }
                note = last;
            }
            let time = continuous + start as i64;
            {
                let Ok(mut w) = self.inputs.window.try_lock() else {
                    return self.inputs.fail();
                };
                w.start = start;
                w.len = end - start;
                w.time = time;
            }
            let stamp = Time::new(time);
            for (slot, bus) in std::iter::once(0)
                .chain(self.buses.outputs.iter().copied())
                .enumerate()
            {
                let dst = if slot == 0 {
                    &mut packet.block.samples
                } else {
                    &mut packet.aux[slot - 1]
                };
                if !render_bus(
                    backend,
                    &stamp,
                    bus,
                    self.outputs[bus as usize],
                    &mut self.planes.0,
                    &mut dst[start..end],
                ) || !self.ready()
                {
                    return self.inputs.fail();
                }
            }
            start = end;
        }
        let Ok(mut w) = self.inputs.window.try_lock() else {
            return self.inputs.fail();
        };
        w.len = 0;
        self.next = Some(continuous + n as i64);
        true
    }
}

fn render_bus(
    backend: &impl Backend,
    time: &Time,
    bus: u32,
    channels: u32,
    planes: &mut Planes,
    output: &mut [[f32; 2]],
) -> bool {
    if !(1..=2).contains(&channels) || !(1..=FRAMES).contains(&output.len()) {
        return false;
    }
    let n = output.len() as u32;
    let mut list = List {
        count: channels,
        buffers: Default::default(),
    };
    for (dst, plane) in list
        .buffers
        .iter_mut()
        .zip(planes.iter_mut())
        .take(channels as usize)
    {
        plane[..n as usize].fill(0.);
        *dst = Buffer {
            channels: 1,
            bytes: n * 4,
            data: plane.as_mut_ptr(),
        };
    }
    let Some(flags) = backend.render(time, bus, n, &mut list) else {
        return false;
    };
    if list.count != channels
        || list.buffers[..channels as usize]
            .iter()
            .zip(planes.iter())
            .any(|(b, p)| b.channels != 1 || b.bytes != n * 4 || !std::ptr::eq(b.data, p.as_ptr()))
    {
        return false;
    }
    for (i, sample) in output.iter_mut().enumerate() {
        let pair = if flags & SILENCE != 0 {
            [0.; 2]
        } else {
            [planes[0][i], planes[channels as usize - 1][i]]
        };
        if !pair.iter().all(|v| v.is_finite()) {
            return false;
        }
        *sample = pair;
    }
    true
}

#[cfg(test)]
mod tests;
