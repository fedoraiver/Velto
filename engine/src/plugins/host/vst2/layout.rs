//! VST2 declares individual pins. Each selected bus addresses a consecutive pair.
use super::{Host, abi::*, callback::Configuration, layout_error};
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

// Packet order is main (if present), then the selected auxiliary buses.
// Equal indices mark a single pin. Keep an invalid route in its own slot.
pub(super) fn pairs(
    channels: usize,
    selected: &[u32],
) -> impl Iterator<Item = Option<[usize; 2]>> + '_ {
    (channels != 0)
        .then_some(0)
        .into_iter()
        .chain(selected.iter().copied())
        .map(move |bus| {
            if bus as usize >= channels.div_ceil(2) {
                return None;
            }
            let left = 2 * bus as usize;
            Some([left, (left + 1).min(channels - 1)])
        })
}

impl Host {
    pub(super) fn connected(&self, io: DeclaredIo, output: bool, pin: i32) -> bool {
        let (channels, selected) = if output {
            (io.outputs, &self.buses.outputs)
        } else {
            (io.inputs, &self.buses.inputs)
        };
        if io.vst2_buses().is_none() || !(0..channels).contains(&pin) {
            return false;
        }
        let bus = pin as u32 / 2;
        bus == 0 || selected.binary_search(&bus).is_ok()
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
            (17, 35, false, PluginRole::Effect, (9, 18)),
            (17, 35, true, PluginRole::Instrument, (9, 18)),
            (0, 128, true, PluginRole::Instrument, (0, 64)),
            (64, 128, false, PluginRole::Effect, (32, 64)),
            (128, 64, true, PluginRole::Instrument, (64, 32)),
            (i32::MAX, 1, false, PluginRole::Effect, (1 << 30, 1)),
            (0, i32::MAX, true, PluginRole::Instrument, (0, 1 << 30)),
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
        for inputs in (0..=17).chain([64, 128]) {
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
        for (inputs, outputs) in [(-1, 2), (i32::MIN, 1), (0, -1), (2, 0), (8, i32::MIN)] {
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
    fn vst2_sparse_routes_keep_packet_order_and_odd_tails() {
        assert_eq!(pairs(0, &[]).next(), None);
        assert!(pairs(1, &[]).eq([Some([0, 0])]));
        assert!(pairs(17, &[1, 8]).eq([Some([0, 1]), Some([2, 3]), Some([16, 16])]));
        assert!(pairs(35, &[17]).eq([Some([0, 1]), Some([34, 34])]));
        assert!(pairs(64, &[31]).eq([Some([0, 1]), Some([62, 63])]));
        assert!(pairs(128, &[32, 63]).eq([Some([0, 1]), Some([64, 65]), Some([126, 127])]));
        assert!(pairs(128, &[64, u32::MAX]).eq([Some([0, 1]), None, None]));
    }

    #[test]
    fn vst2_unavailable_routes_do_not_invalidate_the_pin_declaration() {
        let io = declaration(17, 35, false).io();
        let (inputs, outputs) = io.vst2_buses().unwrap();
        for (input, output) in [(8, 17), (9, 17), (8, 18)] {
            let buses = super::super::Buses {
                inputs: vec![input],
                outputs: vec![output],
            };
            assert_eq!(
                buses.check("vst2", inputs, outputs).is_ok(),
                input == 8 && output == 17
            );
        }
    }
}
