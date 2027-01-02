//! Resolve note destinations once per plan. Audio inputs and mixer controls
//! stay on the source strip, including when its instrument is unavailable.
use super::{Project, Routing};
use crate::model::plugins::InstrumentPart;
use std::collections::HashMap;

pub(super) fn owners<'a>(
    project: &'a Project,
    routing: &Routing,
    slots: &[usize],
    mut instrument: impl FnMut(usize) -> bool,
) -> HashMap<&'a str, usize> {
    project
        .tracks
        .iter()
        .enumerate()
        .filter_map(|(i, track)| {
            let device = track.inserts.first()?.device.as_ref()?;
            (routing.required_inserts[i] > 0 && !device.bypassed && instrument(i))
                .then_some((device.instance_id.as_str(), slots[i]))
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in super::super) struct NoteTarget {
    pub(in super::super) slot: usize,
    part_channel: Option<u8>,
    pub(super) return_slot: Option<usize>,
}

impl NoteTarget {
    pub(super) fn resolve(
        strip: usize,
        part: Option<&InstrumentPart>,
        owners: &HashMap<&str, usize>,
    ) -> Option<Self> {
        Some(match part {
            Some(part) => Self {
                slot: *owners.get(part.instance.as_str())?,
                part_channel: Some(part.midi_channel),
                return_slot: None,
            },
            None => Self {
                slot: strip,
                part_channel: None,
                return_slot: None,
            },
        })
    }

    /// Project, audition and input channels are one-based, worker events zero-based.
    pub(in super::super) fn channel(self, input: u8) -> u8 {
        self.part_channel.unwrap_or(input) - 1
    }

    pub(super) fn is_part(self) -> bool {
        self.part_channel.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        audio::{controls::Compiler, wav},
        plugins::host::offline,
    };

    fn project() -> Project {
        let mut project = crate::format::parse(
            r#"velto 1
title "Parts"
tempo 120
meter 4/4
bars 1
pattern notes 1
  note 1:1 C4 1 90
end
track keys "Keys"
  clip keys_clip 1:1 notes
  insert synth 7
  insert later 11
  send bass_return synth:1 bass 0
  send lead_return synth:2 lead 0
end
track bass "Bass"
  clip bass_clip 1:1 notes
  insert bass_fx 3
  output bus
end
track lead "Lead"
  clip lead_clip 1:1 notes
  output bus
end
track bus "Bus"
  insert bus_fx 5
end
plugin_device shared keys synth vst3 0123456789ABCDEF0123456789ABCDEF - on
plugin_device main_fx keys later vst3 0123456789ABCDEF0123456789ABCDEF - on
plugin_device bass_fx bass bass_fx vst3 0123456789ABCDEF0123456789ABCDEF - on
plugin_device bus_fx bus bus_fx vst3 0123456789ABCDEF0123456789ABCDEF - on
curve_source pedal 2
curve_point pedal down 0 1 hold
curve_point pedal up 2 0 hold
curve_instance sustain pedal 0 2 midi:bass:16:cc:64 s 0 127
finish"#,
        )
        .unwrap();
        for (track, midi_channel, output) in [("keys", 2, 1), ("bass", 16, 2), ("lead", 5, 3)] {
            project.instrument_parts.push(InstrumentPart {
                id: format!("part_{track}"),
                instance: "shared".into(),
                track: track.into(),
                name: track.into(),
                midi_channel,
                output,
                mixer_insert: None,
            });
        }
        project
    }

    #[test]
    fn part_destinations_follow_instance_and_channel_only_when_admitted() {
        let mut p = project();
        p.tracks.reverse();
        let route = p.routing().unwrap();
        let slots = [3, 2, 1, 0];
        let active = owners(&p, &route, &slots, |i| i == 3);
        let absent = owners(&p, &route, &slots, |_| false);
        let mut compiler = Compiler::new(&p, 48000.).unwrap();
        for (i, part_channel) in [(3, 2), (2, 16), (1, 5)] {
            let mut controls = compiler.track(i, &route).unwrap();
            let target = NoteTarget::resolve(slots[i], controls.part, &active).unwrap();
            assert_eq!(target.slot, slots[3]);
            assert_eq!(target.channel(1), part_channel - 1);
            assert_eq!(target.channel(12), part_channel - 1);
            assert_eq!(NoteTarget::resolve(slots[i], controls.part, &absent), None);
            let clip = &p.tracks[i].clips[0];
            let onset = controls.take_onset(&p, 48000., clip, &clip.notes[0]);
            assert_eq!(onset.end, if part_channel == 16 { 48000 } else { 24000 });
        }
        let local = NoteTarget::resolve(slots[0], None, &absent).unwrap();
        assert_eq!((local.slot, local.channel(12)), (slots[0], 11));
        p.tracks[3].inserts[0].device.as_mut().unwrap().bypassed = true;
        let route = p.routing().unwrap();
        assert!(owners(&p, &route, &slots, |i| i == 3).is_empty());
        assert!(!route.edges[3][1].enabled);
    }

    #[test]
    fn part_solo_and_mute_keep_only_the_needed_returns() {
        let mut p = project();
        p.tracks[0].mute = true;
        let route = p.routing().unwrap();
        assert_eq!(route.sources, [false, true, true, true]);
        assert_eq!(route.channels, route.sources);
        assert_eq!(
            super::super::channel_levels(&route),
            [vec![0], vec![1, 2], vec![3]]
        );
        assert!(route.required[0] && !route.edges[0][0].enabled);
        assert!(route.edges[0][1].enabled && route.edges[0][2].enabled);
        assert_eq!(route.required_inserts[0], 1);
        p.tracks[0].mute = false;
        p.tracks[1].mute = true;
        let route = p.routing().unwrap();
        assert_eq!(route.sources, [true, false, true, true]);
        assert!(!route.edges[0][1].enabled && route.edges[0][2].enabled);
        p.tracks[1].mute = false;
        p.tracks[1].solo = true;
        let route = p.routing().unwrap();
        assert_eq!(route.sources, [false, true, false, false]);
        assert_eq!(route.channels, [false, true, false, true]);
        assert!(route.edges[0][1].enabled && !route.edges[0][2].enabled);
        assert_eq!(
            offline::required(&p, &route).unwrap(),
            ["shared", "bass_fx", "bus_fx"]
        );
        p.tracks[1].solo = false;
        p.tracks[0].solo = true;
        let route = p.routing().unwrap();
        assert_eq!(route.channels, [true, false, false, false]);
        assert!(!route.edges[0][1].enabled && !route.edges[0][2].enabled);
        assert_eq!(
            offline::required(&p, &route).unwrap(),
            ["shared", "main_fx"]
        );
    }

    #[test]
    fn part_stems_keep_one_processor_without_sibling_notes_or_later_owner_effects() {
        let p = project();
        for through_master in [false, true] {
            let mut stem = p.clone();
            let route = wav::isolate(&mut stem, "bass", through_master).unwrap();
            assert_eq!(route.sources, [false, true, false, false]);
            let mut expected = vec![vec![0], vec![1]];
            if through_master {
                expected.push(vec![3]);
            }
            assert_eq!(super::super::channel_levels(&route), expected);
            assert_eq!(route.required, [true, true, false, through_master]);
            assert_eq!(route.required_inserts[0], 1);
            assert_eq!(route.timing[1].source_delay, 7);
            assert!(route.edges[0][1].enabled && !route.edges[0][2].enabled);
            assert_eq!(
                stem.tracks
                    .iter()
                    .map(|t| t.clips.len())
                    .collect::<Vec<_>>(),
                [0, 1, 0, 0]
            );
            let mut ids = vec!["shared", "bass_fx"];
            if through_master {
                ids.push("bus_fx");
            }
            assert_eq!(offline::required(&stem, &route).unwrap(), ids);
        }
        let mut main = p.clone();
        let route = wav::isolate(&mut main, "keys", true).unwrap();
        assert_eq!(route.sources, [true, false, false, false]);
        assert_eq!(
            offline::required(&main, &route).unwrap(),
            ["shared", "main_fx"]
        );
        let mut bus = p.clone();
        let route = wav::isolate(&mut bus, "bus", false).unwrap();
        assert_eq!(route.sources, [false, true, true, true]);
        assert!(route.edges[0][1].enabled && route.edges[0][2].enabled);
        assert_eq!(
            offline::required(&bus, &route).unwrap(),
            ["shared", "bass_fx", "bus_fx"]
        );
    }
}
