use super::{
    controls::{Control, Kind},
    *,
};
use crate::{api::Command, format};
use midly::{Format, Header, MidiMessage, Smf, Timing, TrackEventKind::Midi};
use std::fs;

fn write(events: Vec<TrackEvent<'_>>) -> Vec<u8> {
    let mut smf = Smf::new(Header::new(
        Format::SingleTrack,
        Timing::Metrical(PPQ.into()),
    ));
    smf.tracks.push(events);
    let mut bytes = vec![];
    smf.write_std(&mut bytes).unwrap();
    bytes
}

fn control(delta: u32, channel: u8, kind: Kind, value: i16) -> TrackEvent<'static> {
    event(
        delta,
        Midi {
            channel: (channel - 1).into(),
            message: kind.message(value.into()),
        },
    )
}

fn roundtrip(data: &[u8]) -> crate::model::Project {
    let text = import::FileData::read(data)
        .unwrap()
        .arrangement(&Default::default(), &Default::default())
        .unwrap();
    format::parse(&text).unwrap()
}

#[test]
fn grouped_meter_messages_keep_irregular_accents_and_group_only_changes() {
    let p = format::parse("velto 1\ntitle \"Groups\"\ntempo 120\nmeter 7/8 groups 2+2+3 accents 3+2+2\nbars 3\nmeter_point m 2 7/8 groups 3+2+2\nmeter_point n 3 6/8 groups 3+3\ntrack keys \"Keys\"\nclip a 1:1 p\nend\npattern p beats 20\nnote 2:4 60 6 81\nend\nfinish").unwrap();
    let arena = midly::Arena::new();
    let smf = export::encode(&p, &arena).unwrap();
    let mut at = 0;
    let mut meters = vec![];
    for message in &smf.tracks[0] {
        at += message.delta.as_int();
        if let Metadata(Meta::TimeSignature(n, d, clocks, _)) = message.kind {
            meters.push((at, n, d, clocks));
        }
    }
    assert_eq!(meters, [(0, 7, 3, 12), (1680, 7, 3, 12), (3360, 6, 3, 36)]);
    let mut bytes = vec![];
    smf.write_std(&mut bytes).unwrap();
    let again = roundtrip(&bytes);
    for beat in [0., 7., 14.] {
        assert_eq!(p.grouping_at(beat), again.grouping_at(beat));
        assert_eq!(p.meter_at(beat), again.meter_at(beat));
    }
    let note = &again.tracks[0].clips[0].notes[0];
    assert_eq!((note.start, note.length, note.velocity), (10., 6., 81));
}

#[test]
fn channel_controls_preserve_wire_order_meter_changes_and_note_velocity() {
    let bytes = write(vec![
        event(0, Metadata(Meta::Tempo(500000.into()))),
        control(0, 10, Kind::Cc(11), 14),
        control(0, 10, Kind::Bend, -8192),
        control(0, 10, Kind::Cc(11), 78),
        control(0, 10, Kind::Pressure, 93),
        control(0, 10, Kind::Cc(1), 22),
        control(0, 10, Kind::Cc(64), 110),
        event(
            0,
            Midi {
                channel: 9.into(),
                message: MidiMessage::NoteOn {
                    key: 67.into(),
                    vel: 95.into(),
                },
            },
        ),
        control(0, 16, Kind::Cc(11), 27),
        event(1920, Metadata(Meta::TimeSignature(6, 3, 24, 8))),
        event(0, Metadata(Meta::Tempo(1000000.into()))),
        control(240, 10, Kind::Bend, 8191),
        control(0, 10, Kind::Cc(64), 25),
        event(
            240,
            Midi {
                channel: 9.into(),
                message: MidiMessage::NoteOff {
                    key: 67.into(),
                    vel: 0.into(),
                },
            },
        ),
        event(960, Metadata(Meta::EndOfTrack)),
    ]);
    let p = roundtrip(&bytes);
    let mut exported = vec![];
    export::encode(&p, &midly::Arena::new())
        .unwrap()
        .write_std(&mut exported)
        .unwrap();
    let again = roundtrip(&exported);
    for p in [&p, &again] {
        assert_eq!(p.tracks.len(), 2);
        assert_eq!(p.tracks[0].midi_channel, Some(10));
        assert_eq!(p.meter_at(4.), (6, 8));
        assert_eq!(p.tempo_at(4.), 60.);
        assert_eq!(p.seconds_at(5.), 2.5);
        let note = &p.tracks[0].clips[0].notes[0];
        assert_eq!((note.velocity, note.length), (95, 6.));
        for (target, beat, value) in [
            ("midi:t0:10:cc:11", 0., 78.),
            ("midi:t0:10:cc:1", 1., 22.),
            ("midi:t0:10:cc:64", 4.99, 110.),
            ("midi:t0:10:cc:64", 5., 25.),
            ("midi:t0:10:pitch_bend", 0., -8192.),
            ("midi:t0:10:pitch_bend", 5., 8191.),
            ("midi:t0:10:channel_pressure", 0., 93.),
            ("midi:t1:16:cc:11", 0., 27.),
        ] {
            assert_eq!(p.curves.at(target, beat), Some(value), "{target}");
        }
    }
    let smf = Smf::parse(&exported).unwrap();
    let values: Vec<_> = smf.tracks[1]
        .iter()
        .filter_map(|event| {
            if let Midi { channel, message } = event.kind {
                assert_eq!(channel.as_int(), 9);
                Control::decode(10, message).map(|c| c.value)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(values, [14, -8192, 78, 93, 22, 110, 8191, 25]);
}

#[test]
fn controls_rounding_to_one_tick_keep_chronology_and_same_beat_wire_order() {
    let p = format::parse(
        r#"velto 1
title "Dense controls"
tempo 120
meter 4/4
bars 1
track keys "Keys"
  clip a 1:1 phrase
end
pattern phrase 1
  note 1:1 60 1 80
  note 1:2 62 1 90
end
curve_source expression 1
curve_point expression first 0 0.5 hold midi 6 before 4 0.25
curve_point expression later 0.0005 1 hold midi 2
curve_source wheel 1
curve_point wheel start 0 0.75 hold midi 5
curve_instance expr expression 1 1 midi:keys:1:cc:11 e 0 100
curve_instance mod wheel 1 1 midi:keys:1:cc:1 m 0 100
finish
"#,
    )
    .unwrap();
    let arena = midly::Arena::new();
    let smf = export::encode(&p, &arena).unwrap();
    let mut tick = 0;
    let mut messages = Vec::new();
    for event in &smf.tracks[1] {
        tick += event.delta.as_int();
        if let Midi { message, .. } = event.kind
            && tick == u32::from(PPQ)
        {
            messages.push(message);
        }
    }
    assert_eq!(
        messages,
        [
            MidiMessage::NoteOff {
                key: 60.into(),
                vel: 0.into()
            },
            Kind::Cc(11).message(25.),
            Kind::Cc(1).message(75.),
            Kind::Cc(11).message(50.),
            Kind::Cc(11).message(100.),
            MidiMessage::NoteOn {
                key: 62.into(),
                vel: 90.into()
            },
        ]
    );
    let mut bytes = Vec::new();
    smf.write_std(&mut bytes).unwrap();
    let back = roundtrip(&bytes);
    assert_eq!(back.curves.at("midi:t0:1:cc:11", 1.), Some(100.));
}

#[test]
fn add_controls_chases_start_filters_channels_and_undo_restores_exact_text() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("take.velto");
    let original = "velto 1\r\ntitle \"Original\"\r\ntempo 96\r\nmeter 6/8\r\nbars 2\r\ntrack keys \"Keys\" // stay\r\nend\r\nfinish\r\n";
    fs::write(&path, original).unwrap();
    let bytes = write(vec![
        control(0, 2, Kind::Bend, 211),
        control(0, 1, Kind::Cc(1), 7),
        control(0, 2, Kind::Cc(1), 15),
        control(240, 2, Kind::Cc(1), 62),
        control(240, 2, Kind::Bend, 400),
        control(480, 2, Kind::Cc(11), 89),
        event(0, Metadata(Meta::EndOfTrack)),
    ]);
    fs::write(dir.path().join("curve.mid"), bytes).unwrap();
    let mut s = Session::open(path, dir.path().join("s.json"));
    let revision = s.doc.revision;
    assert!(
        s.import_midi(revision, "curve.mid")
            .unwrap_err()
            .1
            .contains("import_midi_controls")
    );
    assert!(s.undo.is_empty());
    let request = |revision| Command::ImportMidiControls {
        revision,
        path: "curve.mid".into(),
        track: "keys".into(),
        beat: Some(1.),
        from_beat: Some(1.),
        channel: Some(2),
    };
    let result = s.execute(request(revision)).unwrap();
    assert_eq!(result["controls"], 3);
    let p = s.project().unwrap();
    assert_eq!((p.bars, p.tempo, p.meter), (2, 96., (6, 8)));
    assert_eq!(p.curves.at("midi:keys:2:cc:1", 1.), Some(62.));
    assert_eq!(p.curves.at("midi:keys:2:pitch_bend", 1.), Some(400.));
    assert_eq!(p.curves.at("midi:keys:2:cc:11", 2.99), None);
    assert_eq!(p.curves.at("midi:keys:2:cc:11", 3.), Some(89.));
    assert!(p.curves.at("midi:keys:1:cc:1", 1.).is_none());
    assert!(s.doc.source.contains(" // stay\r\n"));
    assert!(!s.doc.source.replace("\r\n", "").contains('\n'));
    assert_eq!(s.execute(request(revision)).unwrap_err().0, "conflict");
    assert!(
        s.execute(request(revision + 1))
            .unwrap_err()
            .1
            .contains("Overlapping")
    );
    assert_eq!(s.undo.len(), 1);
    let sources = s.retained_curve_ids().unwrap();
    assert_eq!(sources.len(), 3);
    s.execute(Command::Undo {
        transaction_id: None,
        revision: revision + 1,
    })
    .unwrap();
    assert_eq!(s.read().unwrap(), original);
    assert_eq!(s.retained_curve_ids().unwrap(), sources);

    // Re-importing after undo must not overwrite retained, reusable sources.
    s.execute(request(s.doc.revision)).unwrap();
    assert_eq!(s.retained_curve_ids().unwrap().len(), 6);
    assert!(
        s.project()
            .unwrap()
            .curves
            .sources
            .iter()
            .all(|s| !sources.contains(&s.id))
    );
    assert!(s.audio.is_none());
}

#[test]
fn shared_curve_exports_interpolated_controls_but_velocity_only_at_onset() {
    let p = format::parse("velto 1\ntitle \"Shape\"\ntempo 120\nmeter 4/4\nbars 1\ntrack x \"X\"\nclip a 1:1 p\nend\npattern p 1\nnote 1:2 60 1 15\nend\ncurve_source rise 2\ncurve_point rise a 0 0 linear\ncurve_point rise b 2 1 hold\ncurve_instance vel rise 0 2 track:x:velocity mv 1 127\ncurve_instance expr rise 0 2 midi:x:1:cc:11 me 0 100\ncurve_instance pedal rise 0 2 midi:x:1:cc:64 mp 0 127\nfinish\n").unwrap();
    let mut data = Vec::new();
    export::encode(&p, &midly::Arena::new())
        .unwrap()
        .write_std(&mut data)
        .unwrap();
    let back = roundtrip(&data);
    assert_eq!(p.tracks[0].clips[0].notes[0].velocity, 15);
    assert_eq!(back.tracks[0].clips[0].notes[0].velocity, 64);
    assert_eq!(back.curves.at("midi:t0:1:cc:11", 1.), Some(50.));
    assert_eq!(back.curves.at("midi:t0:1:cc:64", 1.), Some(0.));
    assert_eq!(back.curves.at("midi:t0:1:cc:64", 2.), Some(127.));
}

#[test]
fn note_overrides_leave_midi_channel_messages_unchanged() {
    let source = r#"velto 1 id chord
title "Chord"
tempo 120
meter 4/4
bars 1
pattern p 1
  note 1:1 C4+E4 2 90 id pair
end
track keys "Keys"
  clip a 1:1 p
end
curve_source rise 2
curve_point rise a 0 0 linear
curve_point rise b 2 1 hold
curve_instance global rise 0 2 midi:keys:1:cc:11 m 0 100
finish"#;
    let base = format::parse(source).unwrap();
    let id = &base.tracks[0].clips[0].notes[0].id;
    let edited = format::parse(&source.replace(
        "finish",
        &format!(
            "curve_instance expr rise note {id} midi:keys:1:cc:11 mx 110 40
         curve_instance press rise note {id} midi:keys:1:channel_pressure mp 0 100
         curve_instance bend rise note {id} midi:keys:1:pitch_bend mb -8192 8191
         finish"
        ),
    ))
    .unwrap();
    assert_eq!(
        export::encode(&base, &midly::Arena::new()).unwrap().tracks,
        export::encode(&edited, &midly::Arena::new())
            .unwrap()
            .tracks
    );
}

#[test]
fn unsupported_mid_bar_meter_is_rejected() {
    let bytes = write(vec![
        event(100, Metadata(Meta::TimeSignature(3, 2, 24, 8))),
        event(1, Metadata(Meta::EndOfTrack)),
    ]);
    assert!(
        import::FileData::read(&bytes)
            .err()
            .unwrap()
            .contains("bar boundaries")
    );
}
