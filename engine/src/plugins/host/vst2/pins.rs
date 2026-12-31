//! The native effect can access every declared pin, including disconnected
//! ones. Only the selected buses occupy space in the worker packet.
use super::{
    Buses,
    layout::pairs,
    layout_error,
    shared::{FRAMES, Packet},
};
use std::ptr::null_mut;
use velto_protocol::plugins::DeclaredIo;

type Plane = [f32; FRAMES];
const PIN_BYTES: usize = size_of::<Plane>() + size_of::<*mut f32>();
const BUDGET: usize = 64 * 1024 * 1024;
const OVER_BUDGET: &str = "VST2 pin planes and pointer tables exceed the 64 MiB instance budget";

fn counts(io: DeclaredIo) -> Result<(usize, usize), &'static str> {
    if let Some(error) = layout_error(io) {
        return Err(error);
    }
    let inputs = io.inputs as usize;
    let outputs = io.outputs as usize;
    // Both counts are nonnegative i32s. Divide before multiplying so even
    // the largest valid declaration can be checked without allocating.
    if inputs + outputs > BUDGET / PIN_BYTES {
        return Err(OVER_BUDGET);
    }
    Ok((inputs, outputs))
}

fn allocate<T: Copy>(count: usize, initial: T) -> Result<Vec<T>, &'static str> {
    let mut storage = Vec::new();
    storage
        .try_reserve_exact(count)
        .map_err(|_| "Insufficient memory for VST2 pin planes and pointer tables")?;
    storage.resize(count, initial);
    Ok(storage)
}

pub(super) struct Pins {
    inputs: Vec<Plane>,
    outputs: Vec<Plane>,
    input_ptrs: Vec<*mut f32>,
    output_ptrs: Vec<*mut f32>,
}

impl Pins {
    pub(super) fn new(io: DeclaredIo) -> Result<Self, &'static str> {
        let (inputs, outputs) = counts(io)?;
        Ok(Self {
            inputs: allocate(inputs, [0.; FRAMES])?,
            outputs: allocate(outputs, [0.; FRAMES])?,
            input_ptrs: allocate(inputs, null_mut())?,
            output_ptrs: allocate(outputs, null_mut())?,
        })
    }

    // The response reuses the request slots. Read every selected input first.
    // A plug-in may have written into any plane during the previous call.
    pub(super) fn prepare(&mut self, packet: &Packet, buses: &Buses) -> bool {
        let frames = packet.block.frames as usize;
        if !(1..=FRAMES).contains(&frames)
            || packet.aux.len() != buses.inputs.len().max(buses.outputs.len())
        {
            return false;
        }
        for plane in self.inputs.iter_mut().chain(&mut self.outputs) {
            plane[..frames].fill(0.);
        }
        let sources =
            std::iter::once(&packet.block.samples).chain(&packet.aux[..buses.inputs.len()]);
        for (pair, source) in pairs(self.inputs.len(), &buses.inputs).zip(sources) {
            let Some([left, right]) = pair else {
                return false;
            };
            if left == right {
                for (i, &[l, r]) in source[..frames].iter().enumerate() {
                    self.inputs[left][i] = l.midpoint(r);
                }
            } else {
                for (i, &[l, r]) in source[..frames].iter().enumerate() {
                    self.inputs[left][i] = l;
                    self.inputs[right][i] = r;
                }
            }
        }
        true
    }

    pub(super) fn write_outputs(&self, packet: &mut Packet, buses: &Buses) -> bool {
        let frames = packet.block.frames as usize;
        if !(1..=FRAMES).contains(&frames) || packet.aux.len() < buses.outputs.len() {
            return false;
        }
        for (slot, pair) in pairs(self.outputs.len(), &buses.outputs).enumerate() {
            let Some([left, right]) = pair else {
                return false;
            };
            let dest = if slot == 0 {
                &mut packet.block.samples
            } else {
                &mut packet.aux[slot - 1]
            };
            for (i, out) in dest[..frames].iter_mut().enumerate() {
                let value = [self.outputs[left][i], self.outputs[right][i]];
                if !value.iter().all(|s| s.is_finite()) {
                    return false;
                }
                *out = value;
            }
        }
        true
    }

    // A replacing callback can overwrite the table entries. Rebuild both
    // from the owned planes for every span, even at an unchanged offset.
    // An empty input slice still supplies a non-null, aligned table address.
    pub(super) fn pointers(
        &mut self,
        first: usize,
        end: usize,
    ) -> Option<(&mut [*mut f32], &mut [*mut f32])> {
        if first >= end || end > FRAMES {
            return None;
        }
        for (planes, table) in [
            (&mut self.inputs, &mut self.input_ptrs),
            (&mut self.outputs, &mut self.output_ptrs),
        ] {
            if table.len() != planes.len() {
                return None;
            }
            for (entry, plane) in table.iter_mut().zip(planes) {
                *entry = plane[first..end].as_mut_ptr();
            }
        }
        Some((&mut self.input_ptrs, &mut self.output_ptrs))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vst2_pin_budget_includes_both_tables_and_all_declared_planes() {
        let limit = (BUDGET / (FRAMES * size_of::<f32>() + size_of::<*mut f32>())) as i32;
        let mut io = DeclaredIo {
            inputs: limit - 1,
            outputs: 1,
        };
        assert_eq!(counts(io), Ok(((limit - 1) as usize, 1)));
        io.outputs += 1;
        assert!(io.vst2_buses().is_some());
        assert_eq!(counts(io), Err(OVER_BUDGET));
        assert_eq!(Pins::new(io).err(), Some(OVER_BUDGET));
        io.inputs = i32::MAX;
        io.outputs = i32::MAX;
        assert_eq!(counts(io), Err(OVER_BUDGET));
        io.inputs = -1;
        assert_eq!(counts(io).unwrap_err(), layout_error(io).unwrap());
        io.inputs = i32::MAX;
        io.outputs = 0;
        assert_eq!(counts(io).unwrap_err(), layout_error(io).unwrap());
    }

    #[test]
    fn vst2_split_pointer_indices_cover_only_declared_planes() {
        // Inspect storage and addresses only. No plug-in or processing call.
        for (inputs, outputs) in [(0, 1), (1, 2), (2, 2), (17, 35), (64, 128), (128, 64)] {
            let mut pins = Pins::new(DeclaredIo { inputs, outputs }).unwrap();
            assert_eq!(pins.inputs.len(), inputs as usize);
            assert_eq!(pins.outputs.len(), outputs as usize);
            let planes = pins.inputs.iter().chain(&pins.outputs);
            assert!(planes.clone().flatten().all(|sample| *sample == 0.));
            let bases: Vec<_> = planes.map(|plane| plane.as_ptr().addr()).collect();
            let mut sorted = bases.clone();
            sorted.sort_unstable();
            assert!(sorted.windows(2).all(|w| w[1] - w[0] >= size_of::<Plane>()));
            let tables = (pins.input_ptrs.as_ptr(), pins.output_ptrs.as_ptr());
            assert_ne!(tables.0.addr(), 0);
            assert!(tables.0.is_aligned());
            for (first, end) in [
                (0, 17),
                (17, FRAMES),
                (17, FRAMES),
                (FRAMES - 1, FRAMES),
                (0, FRAMES),
            ] {
                let (ins, outs) = pins.pointers(first, end).unwrap();
                assert_eq!((ins.as_ptr(), outs.as_ptr()), tables);
                assert_eq!((ins.len(), outs.len()), (inputs as usize, outputs as usize));
                for (entry, base) in ins.iter_mut().chain(outs).zip(&bases) {
                    assert_eq!(entry.addr(), base + first * size_of::<f32>());
                    *entry = null_mut();
                }
            }
            assert!(pins.pointers(3, 3).is_none());
            assert!(pins.pointers(2, 1).is_none());
            assert!(pins.pointers(1, FRAMES + 1).is_none());
        }
    }

    #[test]
    fn vst2_compact_slots_keep_odd_tails_and_clear_disconnected_planes() {
        // Signed zeros distinguish channels without producing any signal.
        let mut pins = Pins::new(DeclaredIo {
            inputs: 17,
            outputs: 35,
        })
        .unwrap();
        let buses = Buses {
            inputs: vec![1, 8],
            outputs: vec![17],
        };
        let mut packet = Packet::allocate();
        packet.block.frames = 1;
        packet.block.samples[0] = [-0., 0.];
        packet.aux = vec![[[0.; 2]; FRAMES]; 2];
        packet.aux[0][0] = [0., -0.];
        packet.aux[1][0] = [-0.; 2];
        for plane in pins.inputs.iter_mut().chain(&mut pins.outputs) {
            plane[0] = -0.;
        }
        assert!(pins.prepare(&packet, &buses));
        for (i, plane) in pins.inputs.iter().enumerate() {
            assert_eq!(plane[0].is_sign_negative(), matches!(i, 0 | 3 | 16));
        }
        assert!(pins.outputs.iter().all(|p| p[0].is_sign_positive()));

        pins.outputs[1][0] = -0.;
        pins.outputs[34][0] = -0.;
        assert!(pins.write_outputs(&mut packet, &buses));
        let signs = |pair: [f32; 2]| pair.map(f32::is_sign_negative);
        assert_eq!(signs(packet.block.samples[0]), [false, true]);
        assert_eq!(signs(packet.aux[0][0]), [true, true]);
        // Input slot 1 has no corresponding output and must remain untouched.
        assert_eq!(signs(packet.aux[1][0]), [true, true]);
    }

    #[test]
    fn vst2_zero_input_instrument_uses_only_selected_return_slots() {
        let mut pins = Pins::new(DeclaredIo {
            inputs: 0,
            outputs: 128,
        })
        .unwrap();
        let buses = Buses {
            inputs: vec![],
            outputs: vec![32, 63],
        };
        let mut packet = Packet::allocate();
        packet.block.frames = FRAMES as u32;
        assert!(!pins.prepare(&packet, &buses));
        packet.aux = vec![[[0.; 2]; FRAMES]; 2];
        assert!(pins.prepare(&packet, &buses));
        let last = FRAMES - 1;
        pins.outputs[64][last] = -0.;
        pins.outputs[127][last] = -0.;
        assert!(pins.write_outputs(&mut packet, &buses));
        let signs = |slot: usize| packet.aux[slot][last].map(f32::is_sign_negative);
        assert_eq!(signs(0), [true, false]);
        assert_eq!(signs(1), [false, true]);
        packet.block.frames += 1;
        assert!(!pins.prepare(&packet, &buses));
        assert!(!pins.write_outputs(&mut packet, &buses));
    }
}
