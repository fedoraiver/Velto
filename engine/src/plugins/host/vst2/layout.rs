//! VST2 declares individual pins. Routing masks select whole Velto buses.
use super::{Host, abi::*, callback::Configuration, layout_error, shared::FRAMES};
use velto_protocol::plugins::{DeclaredIo, PluginRole};

impl Configuration {
    pub(super) fn io(self) -> DeclaredIo {
        DeclaredIo {
            inputs: self.inputs,
            outputs: self.outputs,
        }
    }

    // Scan and launch must make the same decision, including after a restore.
    // Defer native queries until their prerequisites have been checked.
    pub(super) fn role(
        self,
        category: impl FnOnce() -> isize,
        midi: impl FnOnce() -> (isize, bool),
        declare: impl FnOnce(DeclaredIo, PluginRole),
    ) -> Result<PluginRole, &'static str> {
        let io = self.io();
        let synth_flag = self.flags & SYNTH != 0;
        if let Some(error) = layout_error(io) {
            declare(
                io,
                if synth_flag {
                    PluginRole::Instrument
                } else {
                    PluginRole::Unknown
                },
            );
            return Err(error);
        }
        let category = category();
        let synth = synth_flag || category == 2;
        let role = if synth || io.inputs == 0 {
            PluginRole::Instrument
        } else {
            PluginRole::Effect
        };
        declare(io, role);
        if category == 10 {
            return Err("VST2 requires a single non-shell effect");
        }
        if self.flags & REPLACING == 0 || self.replace.is_none() {
            return Err("VST2 requires single-precision replacing processing");
        }
        self.validate_parameters()?;
        if role == PluginRole::Instrument {
            let (reply, requested) = midi();
            if reply < 0 || (reply == 0 && !synth && !requested) {
                return Err("VST2 instruments must accept MIDI input");
            }
        }
        Ok(role)
    }
}

// Equal indices mean a single pin. Fold a stereo input onto it, or duplicate
// that output into both sides of the bus. Never borrow the next bus's pin.
pub(super) fn pair(channels: usize, mask: u32, bus: usize) -> Option<[usize; 2]> {
    if bus >= channels.div_ceil(2) || mask & (1 << bus) == 0 {
        return None;
    }
    let left = 2 * bus;
    Some([left, (left + 1).min(channels - 1)])
}

// Rebuild the tables for each automation span. Even a zero-input instrument
// receives a non-null table address for its zero-length slice.
pub(super) fn pointers<const N: usize>(
    planes: &mut [[f32; FRAMES]],
    first: usize,
    end: usize,
) -> Option<[*mut f32; N]> {
    if planes.len() > N || first >= end || end > FRAMES {
        return None;
    }
    let mut table = [std::ptr::null_mut(); N];
    for (entry, plane) in table.iter_mut().zip(planes) {
        *entry = plane[first..end].as_mut_ptr();
    }
    Some(table)
}

impl Host {
    pub(super) fn connected(&self, io: DeclaredIo, output: bool, pin: i32) -> bool {
        let (channels, mask) = if output {
            (io.outputs, self.outputs)
        } else {
            (io.inputs, self.inputs)
        };
        io.vst2_buses().is_some()
            && (0..channels).contains(&pin)
            && pair(channels as usize, mask, pin as usize / 2).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn declaration(inputs: i32, outputs: i32, synth: bool) -> Configuration {
        // SAFETY: only inspect the nullable and scalar fields of this local header.
        let mut effect: Effect = unsafe { std::mem::zeroed() };
        effect.inputs = inputs;
        effect.outputs = outputs;
        effect.id = 42;
        effect.flags = REPLACING | if synth { SYNTH } else { 0 };
        let mut config = unsafe { Configuration::read(&mut effect) };
        // An opaque address for comparison only. Never construct a function pointer.
        config.replace = Some(1);
        config
    }

    #[test]
    fn vst2_wide_declarations_reach_the_same_role_and_layout_checks() {
        for (inputs, outputs, synth, role, buses) in [
            (16, 8, false, PluginRole::Effect, (8, 4)),
            (0, 34, true, PluginRole::Instrument, (0, 17)),
            (16, 34, true, PluginRole::Instrument, (8, 17)),
        ] {
            let mut declared = None;
            let found = declaration(inputs, outputs, synth).role(
                || 1,
                || (1, false),
                |io, role| declared = Some((io, role)),
            );
            assert_eq!(found, Ok(role));
            let io = DeclaredIo { inputs, outputs };
            assert_eq!(declared, Some((io, role)));
            assert_eq!(io.vst2_buses(), Some(buses));
        }
    }

    #[test]
    fn vst2_midi_capability_and_audio_inputs_are_independent() {
        use PluginRole::{Effect, Instrument};
        for inputs in 0..=16 {
            for (flag, category) in [(true, 1), (false, 2)] {
                let config = declaration(inputs, 1, flag);
                for midi in [0, 1] {
                    assert_eq!(
                        config.role(
                            || category,
                            || (midi, false),
                            |_, role| assert_eq!(role, Instrument)
                        ),
                        Ok(Instrument)
                    );
                }
                assert!(config.role(|| category, || (-1, true), |_, _| {}).is_err());
            }
            let config = declaration(inputs, 3, false);
            let role = |reply, requested| config.role(|| 1, || (reply, requested), |_, _| {});
            if inputs == 0 {
                assert!(role(0, false).is_err());
                assert!(role(-1, true).is_err());
                assert_eq!(role(0, true), Ok(Instrument));
                assert_eq!(role(1, false), Ok(Instrument));
            } else {
                assert_eq!(role(1, true), Ok(Effect));
                assert_eq!(config.role(|| 1, || panic!(), |_, _| {}), Ok(Effect));
            }
        }
    }

    #[test]
    fn vst2_rejections_preserve_raw_counts_and_require_a_replacing_callback() {
        for (inputs, outputs) in [
            (-1, 2),
            (i32::MIN, 1),
            (17, 32),
            (i32::MAX, 1),
            (0, -1),
            (2, 0),
            (3, 35),
            (8, i32::MAX),
        ] {
            let mut reported = None;
            let result = declaration(inputs, outputs, true).role(
                || panic!(),
                || panic!(),
                |io, _| reported = Some(io),
            );
            let io = DeclaredIo { inputs, outputs };
            assert_eq!(reported, Some(io));
            assert!(result.is_err());
            assert_eq!(result.err(), layout_error(io));
        }
        let mut config = declaration(16, 34, false);
        assert!(config.role(|| 10, || panic!(), |_, _| {}).is_err());
        for count in [-1, 1, 4097] {
            // A positive count requires a parameter reader.
            config.params = count;
            assert!(config.role(|| 1, || panic!(), |_, _| {}).is_err());
        }
        config.params = 0;
        config.replace = None;
        assert!(config.role(|| 1, || panic!(), |_, _| {}).is_err());
        config.replace = Some(1);
        config.flags &= !REPLACING;
        assert!(config.role(|| 1, || panic!(), |_, _| {}).is_err());
    }

    #[test]
    fn vst2_sparse_bus_indices_never_cross_an_odd_tail() {
        assert_eq!(pair(32, u32::MAX, usize::MAX), None);
        for channels in 0..=34 {
            for mask in [1_u32, 0b1001, 1 | 1 << 16, u32::MAX] {
                for bus in 0..=17 {
                    let left = 2 * bus;
                    let indices = pair(channels, mask, bus);
                    if left >= channels || mask & (1 << bus) == 0 {
                        assert_eq!(indices, None);
                    } else {
                        let [l, r] = indices.unwrap();
                        assert_eq!(l, left);
                        assert_eq!(r, if l + 1 == channels { l } else { l + 1 });
                    }
                }
            }
        }
    }

    #[test]
    fn vst2_split_pointer_indices_cover_only_declared_planes() {
        // Compare addresses only. No replacing callback or sample processing.
        let mut planes = vec![[0.; FRAMES]; 34];
        for count in [0, 1, 3, 8, 15, 16, 31, 32, 33, 34] {
            for (first, end) in [(0, 17), (17, FRAMES), (FRAMES - 1, FRAMES)] {
                let table = pointers::<34>(&mut planes[..count], first, end).unwrap();
                for (pin, pointer) in table[..count].iter().enumerate() {
                    assert_eq!(*pointer, std::ptr::addr_of_mut!(planes[pin][first]));
                }
                assert!(table[count..].iter().all(|p| p.is_null()));
            }
        }
        assert!(pointers::<16>(&mut planes[..17], 0, 1).is_none());
        assert!(pointers::<8>(&mut planes[..8], 3, 3).is_none());
        assert!(pointers::<34>(&mut planes, 1, FRAMES + 1).is_none());
    }
}
