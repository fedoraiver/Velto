//! V2P1 saves the program's parameters underneath temporary curve writes.
//! Processing and state I/O share the rack gate. Editor notifications can
//! invalidate a write from another thread even while its setter is running.
use std::{
    cell::Cell,
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

// Neither sentinel can contain a pair of normalized f32 bit patterns.
const CLEAR: u64 = u64::MAX;
const WRITING: u64 = CLEAR - 1;

pub(super) struct CurveWrite(AtomicU64);
pub(super) type Writes = OnceLock<Box<[CurveWrite]>>;

impl CurveWrite {
    pub fn invalidate(&self) {
        self.0.store(CLEAR, Ordering::Release);
    }

    fn original(pair: u64, live: u32) -> u32 {
        if pair as u32 == live {
            (pair >> 32) as u32
        } else {
            live
        }
    }

    pub fn apply(&self, value: f32, read: impl Fn() -> Option<f32>, set: impl FnOnce()) {
        let previous = self.0.swap(WRITING, Ordering::AcqRel);
        let before = read().filter(|v| (0.0..=1.0).contains(v));
        set();
        // Preserve an intervening edit, even on a parameter that another
        // curve point is about to overwrite. Never infer a quantized value.
        let pair = match before {
            Some(before) if read().map(f32::to_bits) == Some(value.to_bits()) => {
                let original = Self::original(previous, before.to_bits());
                (u64::from(original) << 32) | u64::from(value.to_bits())
            }
            _ => CLEAR,
        };
        let _ = self
            .0
            .compare_exchange(WRITING, pair, Ordering::AcqRel, Ordering::Acquire);
    }

    fn saved(&self, live: u32) -> u32 {
        let pair = self.0.load(Ordering::Acquire);
        if pair as u32 != live {
            self.invalidate();
        }
        Self::original(pair, live)
    }
}

#[derive(Default)]
pub(super) struct ParameterHistory {
    program: Cell<Option<i32>>,
    readback: Cell<Option<Vec<u8>>>,
}

impl ParameterHistory {
    pub fn reset(&self, writes: &Writes, program: i32) {
        if let Some(slots) = writes.get() {
            for slot in slots.iter() {
                slot.invalidate();
            }
            self.program.set(Some(program));
            self.readback.set(None);
        }
    }

    pub fn capture(
        &self,
        writes: &Writes,
        mode: u32,
        program: i32,
        values: &mut [u8],
    ) -> Result<(), String> {
        let count = values.len() / 4;
        let Some(slots) = writes.get() else {
            // Binding::probe reads the unmodified startup state before the
            // processor exists. Allocate once, only for readable V2P1 state.
            writes.get_or_init(|| {
                (0..count)
                    .map(|_| CurveWrite(AtomicU64::new(CLEAR)))
                    .collect()
            });
            self.program.set(Some(program));
            return Ok(());
        };
        if slots.len() != count {
            return Err("VST2 parameter snapshot layout mismatch".into());
        }
        // A manual save must match twice in raw form too. Otherwise a change
        // from the curve value to the original could pass both projected reads.
        if mode == 0 {
            self.readback.set(Some(values.to_vec()));
        } else if self
            .readback
            .take()
            .is_some_and(|raw| raw.as_slice() != &*values)
        {
            return Err("VST2 parameter snapshot readback mismatch".into());
        }
        if self.program.replace(Some(program)) != Some(program) {
            for slot in slots.iter() {
                slot.invalidate();
            }
        }
        for (slot, bytes) in slots.iter().zip(values.chunks_exact_mut(4)) {
            let live = u32::from_le_bytes(bytes.try_into().unwrap());
            bytes.copy_from_slice(&slot.saved(live).to_le_bytes());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(slot: &CurveWrite, before: f32, value: f32) {
        let live = Cell::new(before);
        slot.apply(value, || Some(live.get()), || live.set(value));
    }

    #[test]
    fn vst2_curve_points_keep_saved_bytes_and_preserve_intervening_edits() {
        let history = ParameterHistory::default();
        let writes = Writes::new();
        let capture = |mode, values: [f32; 2]| {
            let mut bytes = values.map(f32::to_le_bytes).concat();
            history.capture(&writes, mode, 0, &mut bytes).unwrap();
            bytes
        };
        let startup = capture(0, [0.125, 0.25]);
        let slot = &writes.get().unwrap()[0];
        point(slot, 0.125, 0.5);
        point(slot, 0.5, 0.75);
        assert_eq!(capture(2, [0.75, 0.25]), startup);

        let saved = capture(0, [0.75, 0.375]);
        assert_ne!(saved, startup);
        assert_eq!(capture(2, [0.75, 0.375]), saved);
        point(slot, 0.75, 1.);
        assert_eq!(capture(2, [1., 0.375]), saved);
        assert_ne!(capture(2, [1., 0.625]), saved);

        // The same automated parameter was silently edited between points.
        point(slot, 0.875, 0.5);
        let edited = capture(2, [0.5, 0.375]);
        assert_ne!(edited, saved);
        assert_eq!(&edited[..4], &0.875f32.to_le_bytes());
        assert_ne!(capture(2, [0.25, 0.375]), edited);
        assert_ne!(capture(2, [0.5, 0.375]), edited);
    }

    #[test]
    fn vst2_save_checks_raw_reads_and_restore_discards_curve_evidence() {
        let history = ParameterHistory::default();
        let writes = Writes::new();
        let capture = |mode, program, live: f32| {
            let mut bytes = live.to_le_bytes();
            history.capture(&writes, mode, program, &mut bytes)?;
            Ok::<_, String>(f32::from_le_bytes(bytes))
        };
        assert_eq!(capture(0, 0, 0.25), Ok(0.25));
        let slot = &writes.get().unwrap()[0];
        point(slot, 0.25, 0.75);
        assert_eq!(capture(0, 0, 0.75), Ok(0.25));
        assert!(capture(2, 0, 0.25).is_err());
        history.reset(&writes, 0);
        assert_eq!(capture(2, 0, 0.75), Ok(0.75));
        point(slot, 0.5, 0.75);
        assert_eq!(capture(2, 0, 0.75), Ok(0.5));
        assert_eq!(capture(2, 1, 0.75), Ok(0.75));
    }

    #[test]
    fn vst2_missing_or_inexact_reads_and_concurrent_edits_never_hide_live_values() {
        let slot = CurveWrite(AtomicU64::new(CLEAR));
        let value = 0.75f32;
        for after in [None, Some(0.5), Some(f32::NAN)] {
            let live = Cell::new(Some(0.25));
            slot.apply(value, || live.get(), || live.set(after));
            assert_eq!(slot.saved(value.to_bits()), value.to_bits());
        }
        let live = Cell::new(None);
        slot.apply(value, || live.get(), || live.set(Some(value)));
        assert_eq!(slot.saved(value.to_bits()), value.to_bits());
        let live = Cell::new(Some(0.25));
        slot.apply(
            value,
            || live.get(),
            || {
                live.set(Some(value));
                std::thread::scope(|scope| {
                    scope.spawn(|| slot.invalidate());
                });
            },
        );
        assert_eq!(slot.saved(value.to_bits()), value.to_bits());
    }
}
