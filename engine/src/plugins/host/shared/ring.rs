//! The header owns only atomics. The two variable-length arrays follow it
//! in the same mapping. Only local, checked offsets can address their slots.
use super::{Acquire, AtomicU32, AtomicU64, Bus, Mapping, PREFIX, Packet, Relaxed, Release, SLOTS};
use std::{mem::MaybeUninit, ptr};

const LIMIT: usize = 64 * 1024 * 1024;
const BUDGET_ERROR: &str = "Insufficient resources: plugin shared memory exceeds 64 MiB";

#[derive(Clone, Copy, Debug)]
struct Slots {
    offset: usize,
    stride: usize,
    count: usize,
}

impl Slots {
    fn append(offset: usize, count: usize) -> Result<(Self, usize), &'static str> {
        let stride = count
            .checked_mul(size_of::<Bus>())
            .and_then(|bytes| bytes.checked_add(PREFIX))
            .ok_or(BUDGET_ERROR)?;
        let end = stride
            .checked_mul(SLOTS)
            .and_then(|bytes| bytes.checked_add(offset))
            .filter(|&bytes| bytes <= LIMIT)
            .ok_or(BUDGET_ERROR)?;
        Ok((
            Self {
                offset,
                stride,
                count,
            },
            end,
        ))
    }
}

#[derive(Clone, Copy, Debug)]
pub(in super::super) struct Layout {
    inputs: Slots,
    outputs: Slots,
    bytes: u32,
}

impl Layout {
    pub(in super::super) fn new(inputs: usize, outputs: usize) -> Result<Self, &'static str> {
        let (inputs, next) = Slots::append(size_of::<Shared>(), inputs)?;
        let (outputs, end) = Slots::append(next, outputs)?;
        Ok(Self {
            inputs,
            outputs,
            bytes: end as u32,
        })
    }

    pub(in super::super) fn bytes(self) -> u32 {
        self.bytes
    }

    pub(in super::super) fn packet(self) -> Result<Box<Packet>, String> {
        Packet::with_aux(self.inputs.count.max(self.outputs.count))
    }

    pub(super) fn matches(self, inputs: usize, outputs: usize) -> bool {
        self.inputs.count == inputs && self.outputs.count == outputs
    }
}

#[repr(C, align(64))]
#[derive(Default)]
struct Counters {
    write: AtomicU32,
    read: AtomicU32,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct Shared {
    inputs: Counters,
    outputs: Counters,
    pub(super) plan: AtomicU64,
    pub(super) fault: AtomicU32,
    pub(super) editor: super::super::pointer::Signal,
    input_stride: AtomicU32,
    output_stride: AtomicU32,
}

impl Shared {
    // Equal totals can hide a different split between requests and replies.
    // Compare both strides once. Never consult shared sizes on the hot path.
    #[cfg(any(test, all(windows, target_arch = "x86_64")))]
    pub(super) fn publish(&self, layout: Layout) {
        self.input_stride
            .store(layout.inputs.stride as u32, Relaxed);
        self.output_stride
            .store(layout.outputs.stride as u32, Release);
    }

    #[cfg(any(test, all(windows, target_arch = "x86_64")))]
    pub(super) fn matches(&self, layout: Layout) -> bool {
        self.output_stride.load(Acquire) as usize == layout.outputs.stride
            && self.input_stride.load(Relaxed) as usize == layout.inputs.stride
    }
}

impl Mapping {
    fn ring<'a>(&'a self, counters: &'a Counters, slots: Slots) -> Ring<'a> {
        Ring {
            counters,
            slots,
            base: self.ptr.as_ptr().cast(),
        }
    }

    pub(super) fn inputs(&self) -> Ring<'_> {
        self.ring(&self.data().inputs, self.layout.inputs)
    }

    pub(super) fn outputs(&self) -> Ring<'_> {
        self.ring(&self.data().outputs, self.layout.outputs)
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    pub(in super::super) fn pending_input(&self) -> bool {
        let ring = &self.data().inputs;
        ring.read.load(Acquire) != ring.write.load(Acquire)
    }
}

pub(super) struct Ring<'a> {
    counters: &'a Counters,
    slots: Slots,
    base: *mut MaybeUninit<u8>,
}

impl Ring<'_> {
    fn slot(&self, index: u32) -> *mut MaybeUninit<u8> {
        let offset = self.slots.offset + (index as usize % SLOTS) * self.slots.stride;
        // SAFETY: Slots::append checked every slot through the end of the
        // last stride. The counters borrow keeps the entire view mapped.
        unsafe { self.base.add(offset) }
    }

    pub(super) fn push(&self, p: &Packet) -> bool {
        let w = self.counters.write.load(Relaxed);
        if w.wrapping_sub(self.counters.read.load(Acquire)) >= SLOTS as u32
            || p.aux.len() < self.slots.count
        {
            return false;
        }
        let slot = self.slot(w);
        // SAFETY: this producer owns the slot until publication. Copy the
        // C prefix including possible padding, then only the selected planes.
        unsafe {
            ptr::copy_nonoverlapping(ptr::from_ref(p).cast(), slot, PREFIX);
            ptr::copy_nonoverlapping(
                p.aux.as_ptr().cast(),
                slot.add(PREFIX),
                self.slots.stride - PREFIX,
            );
        }
        self.counters.write.store(w.wrapping_add(1), Release);
        true
    }

    pub(super) fn pop(&self, p: &mut Packet) -> bool {
        let r = self.counters.read.load(Relaxed);
        let n = self.counters.write.load(Acquire).wrapping_sub(r);
        if n == 0 || n > SLOTS as u32 || p.aux.len() < self.slots.count {
            return false;
        }
        let slot = self.slot(r);
        // SAFETY: the consumer owns the acquired slot until the release
        // store. Only numeric fields accept wire bytes. Vec metadata is local.
        unsafe {
            ptr::copy_nonoverlapping(slot, ptr::from_mut(p).cast(), PREFIX);
            ptr::copy_nonoverlapping(
                slot.add(PREFIX),
                p.aux.as_mut_ptr().cast(),
                self.slots.stride - PREFIX,
            );
        }
        self.counters.read.store(r.wrapping_add(1), Release);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::host::Buses;

    #[test]
    fn stereo_bus_metadata_sizes_only_selected_planes_in_each_direction() {
        let plain = Layout::new(0, 0).unwrap();
        let header = size_of::<Shared>();
        assert_eq!(plain.bytes() as usize, header + 2 * SLOTS * 12600);
        assert!(Packet::allocate().aux.is_empty());
        let mut buses = Buses {
            inputs: vec![31],
            outputs: vec![3, 63],
        };
        let sparse = buses.layout(1).unwrap();
        let plane = size_of::<Bus>();
        assert!(sparse.matches(1, 2));
        assert_eq!(sparse.packet().unwrap().aux.len(), 2);
        assert_eq!(sparse.inputs.offset, header);
        assert_eq!(sparse.inputs.stride, PREFIX + plane);
        assert_eq!(sparse.outputs.offset, header + SLOTS * (PREFIX + plane));
        assert_eq!(sparse.outputs.stride, PREFIX + 2 * plane);
        assert_eq!(
            sparse.bytes() as usize,
            plain.bytes() as usize + 3 * SLOTS * plane
        );
        // Renumbering the same slots needs no planes for intermediate buses.
        buses.inputs[0] = 1;
        buses.outputs = vec![1, 2];
        assert_eq!(buses.layout(1).unwrap().bytes(), sparse.bytes());
        buses.outputs.clear();
        assert_eq!(buses.layout(1).unwrap().packet().unwrap().aux.len(), 1);
        buses.inputs.clear();
        assert_eq!(buses.layout(1).unwrap().bytes(), plain.bytes());
    }

    #[test]
    fn stereo_bus_metadata_rejects_swapped_strides_and_arithmetic_overflow() {
        let header = Shared::default();
        let original = Layout::new(1, 2).unwrap();
        let swapped = Layout::new(2, 1).unwrap();
        assert_eq!(original.bytes(), swapped.bytes());
        assert!(!header.matches(original));
        header.publish(original);
        assert!(header.matches(original));
        assert!(!header.matches(swapped));
        assert!(!original.matches(2, 1));
        let base = Layout::new(0, 0).unwrap().bytes() as usize;
        let available = (LIMIT - base) / (SLOTS * size_of::<Bus>());
        assert!(Layout::new(1, available - 1).is_ok());
        assert_eq!(Layout::new(1, available).unwrap_err(), BUDGET_ERROR);
        for count in [
            usize::MAX,
            usize::MAX / size_of::<Bus>(),
            usize::MAX / size_of::<Bus>() / 2,
        ] {
            assert_eq!(Layout::new(count, 0).unwrap_err(), BUDGET_ERROR);
            assert_eq!(Layout::new(0, count).unwrap_err(), BUDGET_ERROR);
            assert!(Packet::with_aux(count).is_err());
        }
    }
}
