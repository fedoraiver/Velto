//! Wire adapters translate complete channel messages. Strip indices start at zero.
//! No adapter owns a device, routes performance MIDI or changes project state.
pub(crate) const STRIPS: usize = 8;
pub(crate) const MAX_POSITION: u16 = 0x3fff;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Switch {
    Solo,
    Mute,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Control {
    Touch(usize, bool),
    Fader(usize, u16),
    Switch(usize, Switch, bool),
    Bank { next: bool, down: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Feedback {
    Motor(usize, u16),
    Lamp(usize, Switch, bool),
}

pub(crate) trait Adapter {
    fn decode(&self, bytes: &[u8]) -> Option<Control>;
    fn encode(&self, feedback: Feedback) -> [u8; 3];
}

pub(crate) fn adapter(id: &str) -> Option<&'static dyn Adapter> {
    match id {
        "mackie_control" => Some(&MackieControl),
        _ => None,
    }
}

struct MackieControl;

impl Adapter for MackieControl {
    fn decode(&self, bytes: &[u8]) -> Option<Control> {
        let &[status, key, value] = bytes else {
            return None;
        };
        if key > 127 || value > 127 {
            return None;
        }
        match status {
            0xe0..=0xe7 => Some(Control::Fader(
                usize::from(status - 0xe0),
                u16::from(key) | (u16::from(value) << 7),
            )),
            0x80 | 0x90 => {
                let down = status == 0x90 && value != 0;
                let strip = usize::from(key & 7);
                match key {
                    0x08..=0x0f => Some(Control::Switch(strip, Switch::Solo, down)),
                    0x10..=0x17 => Some(Control::Switch(strip, Switch::Mute, down)),
                    0x2e | 0x2f => Some(Control::Bank {
                        next: key == 0x2f,
                        down,
                    }),
                    0x68..=0x6f => Some(Control::Touch(strip, down)),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn encode(&self, feedback: Feedback) -> [u8; 3] {
        match feedback {
            Feedback::Motor(strip, position) => [
                0xe0 + strip as u8,
                (position & 127) as u8,
                (position >> 7) as u8,
            ],
            Feedback::Lamp(strip, switch, on) => {
                let base = match switch {
                    Switch::Solo => 0x08,
                    Switch::Mute => 0x10,
                };
                [0x90, base + strip as u8, if on { 127 } else { 0 }]
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mackie_control_round_trips_every_strip_and_wire_extreme() {
        let mcu = adapter("mackie_control").unwrap();
        assert!(adapter("other").is_none());
        for strip in 0..STRIPS {
            for position in [0, 1, 127, 128, 8192, MAX_POSITION] {
                let bytes = mcu.encode(Feedback::Motor(strip, position));
                assert_eq!(mcu.decode(&bytes), Some(Control::Fader(strip, position)));
            }
            for switch in [Switch::Mute, Switch::Solo] {
                for on in [false, true] {
                    let bytes = mcu.encode(Feedback::Lamp(strip, switch, on));
                    assert_eq!(mcu.decode(&bytes), Some(Control::Switch(strip, switch, on)));
                }
            }
        }
        assert_eq!(mcu.encode(Feedback::Motor(7, 129)), [0xe7, 1, 1]);
        assert_eq!(
            mcu.encode(Feedback::Lamp(3, Switch::Mute, true)),
            [0x90, 0x13, 127]
        );
        assert_eq!(
            mcu.decode(&[0x80, 0x0f, 64]),
            Some(Control::Switch(7, Switch::Solo, false))
        );
        assert_eq!(mcu.decode(&[0x90, 0x68, 1]), Some(Control::Touch(0, true)));
        assert_eq!(mcu.decode(&[0x90, 0x6f, 0]), Some(Control::Touch(7, false)));
        for (key, next) in [(0x2e, false), (0x2f, true)] {
            assert_eq!(
                mcu.decode(&[0x90, key, 127]),
                Some(Control::Bank { next, down: true })
            );
        }
    }

    #[test]
    fn mackie_control_rejects_malformed_data_and_unmapped_controls() {
        for bytes in [
            &[][..],
            &[0x90, 0x68],
            &[0x90, 0x68, 1, 0],
            &[0x90, 0x68, 128],
            &[0xe1, 128, 0],
            &[0xe8, 0, 64],
            &[0x91, 0x10, 127],
            &[0x90, 0x70, 127],
            &[0xb0, 0x10, 127],
            &[0x90, 0x18, 127],
        ] {
            assert_eq!(MackieControl.decode(bytes), None, "{bytes:?}");
        }
    }
}
