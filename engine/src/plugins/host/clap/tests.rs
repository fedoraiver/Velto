//! Static CLAP declarations and worker-owned storage only. This entry never
//! links the module loader, editor, instance lifecycle or process callback.
#[allow(dead_code)]
#[path = "abi.rs"]
mod abi;
#[path = "buffers.rs"]
mod buffers;
#[path = "ports.rs"]
mod ports;
#[path = "reuse.rs"]
mod reuse;

use super::{Buses, shared};
use abi::{AudioPort, Midi, Note, NotePort};
use buffers::Buffers;
use ports::{AudioInputs, DIALECTS, NoteTarget};
use velto_protocol::plugins::PluginRole::{Effect, Instrument, Unknown};

fn audio(index: u32, channels: u32) -> AudioPort {
    AudioPort {
        id: 100_000 - index,
        name: [0; 256],
        flags: u32::from(index == 0),
        channel_count: channels,
        port_type: std::ptr::null(),
        in_place_pair: u32::MAX,
    }
}

#[test]
fn clap_ports_validate_declared_types_main_flags_and_ids_in_each_direction() {
    for (channels, kind, valid) in [
        (1, c"", true),
        (2, c"", true),
        (1, c"mono", true),
        (2, c"stereo", true),
        (0, c"", false),
        (3, c"", false),
        (u32::MAX, c"stereo", false),
        (1, c"stereo", false),
        (2, c"mono", false),
        (2, c"surround", false),
    ] {
        assert_eq!(audio(23, channels).validate(false, 23, kind).is_ok(), valid);
    }
    assert!(audio(0, 2).validate(true, 1, c"").is_err());
    assert!(audio(1, 2).validate(false, 0, c"").is_err());
    let mut invalid = audio(7, 2);
    invalid.id = u32::MAX;
    assert!(invalid.validate(false, 7, c"").is_err());

    // Unwired declarations are still checked, even after the last tap.
    let error = Buffers::new(
        AudioInputs::Effect(1),
        64,
        Buses::default(),
        |input, index| {
            let mut port = audio(index, 1);
            if index == 63 {
                port.id = audio(1, 1).id;
            }
            port.validate(input, index, c"")
        },
    )
    .err()
    .unwrap();
    assert!(error.contains("Duplicate CLAP output"));
}

#[test]
fn clap_ports_reject_invalid_wiring_counts_and_budgets_before_large_allocations() {
    for (inputs, outputs, reason) in [
        (AudioInputs::Effect(1), 0, "main audio output"),
        (AudioInputs::Effect(u32::MAX), 1, "overflow"),
        (AudioInputs::Instrument(0), u32::MAX, "64 MiB"),
        (AudioInputs::Instrument(u32::MAX), 1, "overflow"),
        (AudioInputs::Instrument(80_000), 80_000, "64 MiB"),
        (AudioInputs::Effect(80_000), 80_000, "64 MiB"),
    ] {
        let error = Buffers::new(inputs, outputs, Buses::default(), |_, _| unreachable!())
            .err()
            .unwrap();
        assert!(error.contains(reason), "{error}");
    }
    // The mono lower bound fits, but the actual stereo planes do not.
    let error = Buffers::new(
        AudioInputs::Effect(40_000),
        40_000,
        Buses::default(),
        |input, index| audio(index, 2).validate(input, index, c""),
    )
    .err()
    .unwrap();
    assert!(error.contains("64 MiB"));
    for (inputs, outputs, reason) in [
        (vec![0], vec![], "positive"),
        (vec![1, 1], vec![], "increasing"),
        (vec![], vec![2, 1], "increasing"),
        (vec![3], vec![], "input 3 is unavailable"),
        (vec![], vec![u32::MAX], "output 4294967295 is unavailable"),
    ] {
        let error = Buffers::new(
            AudioInputs::Effect(3),
            3,
            Buses { inputs, outputs },
            |input, index| audio(index, 1).validate(input, index, c""),
        )
        .err()
        .unwrap();
        assert!(error.contains(reason), "{error}");
    }
}

#[test]
fn clap_ports_sparse_mono_and_stereo_share_only_the_packet_slots() {
    let buses = Buses {
        inputs: vec![1, 257, 512],
        outputs: vec![33, 1024],
    };
    let mut buffers = Buffers::new(AudioInputs::Effect(513), 1025, buses, |input, index| {
        let mono = matches!((input, index), (true, 257) | (false, 0 | 33));
        audio(index, if mono { 1 } else { 2 }).validate(input, index, c"")
    })
    .unwrap();
    let mut main = [[0.; 2]; shared::FRAMES];
    let mut aux = [[[0.; 2]; shared::FRAMES]; 3];
    main[0] = [1., 2.];
    aux[0][0] = [3., 4.];
    aux[1][0] = [5., 7.];
    aux[2][0] = [8., 9.];
    aux[0][1] = [11., 12.];
    assert!(buffers.prepare(1, &main, &aux[..2]).is_none());
    assert!(buffers.prepare(0, &main, &aux).is_none());
    assert!(buffers.prepare(shared::FRAMES + 1, &main, &aux).is_none());
    let (inputs, outputs) = buffers.prepare(1, &main, &aux).unwrap();
    assert_eq!((inputs.len(), outputs.len()), (513, 1025));
    assert_eq!(
        (inputs[257].channel_count, outputs[33].channel_count),
        (1, 1)
    );
    assert_eq!(
        (inputs[512].channel_count, outputs[1024].channel_count),
        (2, 2)
    );
    // SAFETY: each returned data32 array has one live pointer per declared
    // channel. Only inspect the first scalar in these worker-owned planes.
    unsafe {
        assert_eq!(**inputs[0].data32, 1.);
        assert_eq!(*(*inputs[1].data32.add(1)), 4.);
        assert_eq!(**inputs[257].data32, 6.);
        assert_eq!(*(*inputs[512].data32.add(1)), 9.);
        assert_eq!(**inputs[256].data32, 0.);
        **outputs[0].data32 = 10.;
        **outputs[32].data32 = 99.;
        **outputs[33].data32 = 20.;
        **outputs[1024].data32 = 30.;
        *(*outputs[1024].data32.add(1)) = 40.;
        assert_eq!(**outputs[32].data32, 99.);
        assert_eq!(**inputs[257].data32, 6.);
    }
    outputs[33].constant_mask = 1;
    outputs[33].data32 = std::ptr::null_mut();
    assert!(buffers.write(1, &mut main, &mut aux));
    assert_eq!(main[0], [10., 10.]);
    assert_eq!(aux[0][0], [20., 20.]);
    assert_eq!(aux[1][0], [30., 40.]);
    assert_eq!(aux[2][0], [8., 9.]);
    assert_eq!(aux[0][1], [11., 12.]);
    let (_, outputs) = buffers.prepare(1, &main, &aux).unwrap();
    assert_eq!(outputs[33].constant_mask, 0);
    assert!(!outputs[33].data32.is_null());
    // SAFETY: prepare has refreshed all output pointers and cleared the span.
    unsafe {
        assert_eq!(**outputs[33].data32, 0.);
        assert_eq!(**outputs[32].data32, 0.);
        **outputs[1024].data32 = f32::NAN;
    }
    assert!(!buffers.write(1, &mut main, &mut aux));
}

#[test]
fn clap_ports_zero_input_instrument_always_has_a_main_output() {
    let mut buffers = Buffers::new(
        AudioInputs::Instrument(0),
        2,
        Buses::default(),
        |input, index| {
            assert!(!input);
            audio(index, 2).validate(input, index, c"stereo")
        },
    )
    .unwrap();
    let mut main = [[1.; 2]; shared::FRAMES];
    let (inputs, outputs) = buffers.prepare(shared::FRAMES, &main, &[]).unwrap();
    assert!(inputs.is_empty());
    assert_eq!(outputs.len(), 2);
    assert!(buffers.write(shared::FRAMES, &mut main, &mut []));
    assert_eq!(main, [[0.; 2]; shared::FRAMES]);
}

#[test]
fn clap_ports_instrument_keeps_a_paired_non_main_input_silent() {
    let layout = AudioInputs::classify(1, Instrument, Instrument, 0).unwrap();
    assert_eq!(layout, AudioInputs::Instrument(1));
    let target = NoteTarget::select(layout.is_instrument(), 1, 0, |_| Ok(note_port(32, 7, 1)));
    assert_eq!(target, Ok(Some(NoteTarget::Clap(0))));
    assert_eq!(layout.routed(), 0);
    let buses = Buses {
        inputs: vec![],
        outputs: vec![2],
    };
    let mut buffers = Buffers::new(layout, 3, buses, |input, index| {
        let mut port = audio(index, 2);
        // Surge XT pairs input zero with the main output for optional
        // in-place processing. The host keeps their storage separate.
        if input {
            port.id = 32768;
            port.flags = 0;
            port.in_place_pair = 1;
        } else {
            port.id = index + 1;
            if index == 0 {
                port.in_place_pair = 32768;
            }
        }
        port.validate(input, index, c"stereo")
    })
    .unwrap();
    let mut main = [[1., 2.]; shared::FRAMES];
    let mut aux = [[[3., 4.]; shared::FRAMES]];
    for _ in 0..2 {
        let (inputs, outputs) = buffers.prepare(shared::FRAMES, &main, &aux).unwrap();
        assert_eq!((inputs.len(), outputs.len()), (1, 3));
        assert_eq!(inputs[0].channel_count, 2);
        // SAFETY: each stereo port has two owned planes of FRAMES samples.
        // Dirty the private input planes to check the next block's reset.
        unsafe {
            let left = *inputs[0].data32;
            let right = *inputs[0].data32.add(1);
            assert_ne!(left, right);
            assert_eq!(*left, 0.);
            assert_eq!(*right.add(shared::FRAMES - 1), 0.);
            *left = 9.;
            *right.add(shared::FRAMES - 1) = 10.;
            **outputs[0].data32 = 5.;
            **outputs[2].data32 = 6.;
            assert_eq!(*left, 9.);
        }
        assert!(buffers.write(shared::FRAMES, &mut main, &mut aux));
        assert_eq!(main[0], [5., 0.]);
        assert_eq!(aux[0][0], [6., 0.]);
    }
}

#[test]
fn clap_ports_silent_instrument_inputs_still_enforce_wiring_flags_and_types() {
    assert!(AudioInputs::classify(1, Instrument, Instrument, 1).is_err());
    let layout = AudioInputs::Instrument(2);
    let buses = Buses {
        inputs: vec![1],
        outputs: vec![],
    };
    assert!(Buffers::new(layout, 1, buses, |_, _| unreachable!()).is_err());
    let error = Buffers::new(
        AudioInputs::Instrument(1),
        1,
        Buses::default(),
        |input, index| audio(index, 2).validate(input, index, c"stereo"),
    )
    .err()
    .unwrap();
    assert!(error.contains("main audio input"));
    for (flags, channels, id) in [(1, 1, 42), (0, 3, 42), (0, 1, 100_000)] {
        assert!(
            Buffers::new(layout, 1, Buses::default(), |input, index| {
                let mut port = audio(index, 1);
                if input && index == 0 {
                    port.flags = 0;
                } else if input {
                    port.flags = flags;
                    port.channel_count = channels;
                    port.id = id;
                }
                port.validate(input, index, c"")
            })
            .is_err()
        );
    }
    // Both a routed effect input and an instrument output require a main port.
    for layout in [AudioInputs::Effect(1), AudioInputs::Instrument(1)] {
        assert!(
            Buffers::new(layout, 1, Buses::default(), |input, index| {
                let mut port = audio(index, 2);
                if input || layout.is_instrument() {
                    port.flags = 0;
                }
                port.validate(input, index, c"")
            })
            .is_err()
        );
    }
}

#[test]
fn clap_ports_output_only_slots_never_feed_unwired_inputs() {
    let buses = Buses {
        inputs: vec![],
        outputs: vec![1, 65],
    };
    let mut buffers = Buffers::new(AudioInputs::Effect(2), 66, buses, |input, index| {
        audio(index, 1).validate(input, index, c"mono")
    })
    .unwrap();
    let mut main = [[0.; 2]; shared::FRAMES];
    main[0] = [4., 2.];
    let mut aux = [[[9.; 2]; shared::FRAMES]; 2];
    let (inputs, outputs) = buffers.prepare(1, &main, &aux).unwrap();
    // SAFETY: both input ports and every output have one owned mono plane.
    unsafe {
        assert_eq!(**inputs[0].data32, 3.);
        assert_eq!(**inputs[1].data32, 0.);
        **outputs[1].data32 = 1.;
        **outputs[65].data32 = 2.;
    }
    assert!(buffers.write(1, &mut main, &mut aux));
    assert_eq!(aux[0][0], [1., 1.]);
    assert_eq!(aux[1][0], [2., 2.]);
}

fn note_port(id: u32, supported: u32, preferred: u32) -> NotePort {
    NotePort {
        id,
        supported_dialects: supported,
        preferred_dialect: preferred,
        name: [0; 256],
    }
}

#[test]
fn clap_ports_effect_validates_note_inputs_without_selecting_a_target() {
    for stage in [0, 1] {
        let layout = AudioInputs::classify(2, Effect, Effect, stage).unwrap();
        assert_eq!(layout, AudioInputs::Effect(2));
        assert_eq!(layout.routed(), 2);
        let mut visited = Vec::new();
        let target = NoteTarget::select(layout.is_instrument(), 3, 0, |index| {
            visited.push(index);
            Ok(note_port(index, 1 << index, 1 << index))
        });
        assert_eq!(target, Ok(None));
        assert_eq!(visited, [0, 1, 2]);
    }
    let buses = Buses {
        inputs: vec![1],
        outputs: vec![],
    };
    let mut buffers = Buffers::new(AudioInputs::Effect(2), 1, buses, |input, index| {
        audio(index, 2).validate(input, index, c"stereo")
    })
    .unwrap();
    let main = [[1., 2.]; shared::FRAMES];
    let sidechain = [[3., 4.]; shared::FRAMES];
    let (inputs, _) = buffers.prepare(1, &main, &[sidechain]).unwrap();
    // SAFETY: prepare returned two stereo ports backed by distinct live planes.
    unsafe {
        assert_eq!(**inputs[0].data32, 1.);
        assert_eq!(**inputs[1].data32, 3.);
    }
}

#[test]
fn clap_ports_unrouted_effect_notes_still_require_valid_declarations() {
    assert_eq!(
        NoteTarget::select(false, 1, 0, |_| Ok(note_port(0, 8, 8))),
        Ok(None)
    );
    for (id, dialect) in [(0, 1), (u32::MAX, 1), (1, 0)] {
        assert!(
            NoteTarget::select(false, 2, 0, |i| {
                Ok(if i == 0 {
                    note_port(0, 1, 1)
                } else {
                    note_port(id, dialect, 1)
                })
            })
            .is_err()
        );
    }
    assert!(NoteTarget::select(false, 1, 0, |_| Err("unreadable".into())).is_err());
    for (inputs, outputs) in [(1, 1), (65537, 0)] {
        assert!(NoteTarget::select(false, inputs, outputs, |_| unreachable!()).is_err());
    }
}

#[test]
fn clap_ports_do_not_infer_an_instrument_from_an_effect_or_conflicting_roles() {
    assert_eq!(
        AudioInputs::classify(0, Unknown, Unknown, 0),
        Ok(AudioInputs::Instrument(0))
    );
    assert_eq!(
        AudioInputs::classify(1, Unknown, Unknown, 0),
        Ok(AudioInputs::Effect(1))
    );
    assert!(AudioInputs::classify(0, Instrument, Instrument, 1).is_err());
    for role in [Effect, Unknown] {
        assert!(AudioInputs::classify(1, Instrument, role, 0).is_err());
        assert!(AudioInputs::classify(1, role, Instrument, 0).is_err());
        assert!(AudioInputs::classify(0, Effect, role, 0).is_err());
        assert!(AudioInputs::classify(0, role, Effect, 0).is_err());
    }
}

#[test]
fn clap_ports_choose_a_supported_note_dialect_and_check_remaining_inputs() {
    assert_eq!(DIALECTS, 7);
    for (supported, preferred, target) in [
        (1, 1, NoteTarget::Clap(1)),
        (2, 2, NoteTarget::Midi(1)),
        (3, 1, NoteTarget::Clap(1)),
        (3, 2, NoteTarget::Midi(1)),
        (4, 4, NoteTarget::Midi(1)),
        (5, 4, NoteTarget::Midi(1)),
    ] {
        let selected = NoteTarget::select(true, 2, 0, |i| {
            Ok(if i == 0 {
                note_port(10, 8, 8)
            } else {
                note_port(20, supported, preferred)
            })
        });
        assert_eq!(selected.unwrap(), Some(target));
    }
    assert!(NoteTarget::select(true, 2, 0, |_| Ok(note_port(1, 1, 1))).is_err());
    for (input, output) in [(0, 0), (1, 1), (65537, 0)] {
        assert!(NoteTarget::select(true, input, output, |_| unreachable!()).is_err());
    }
    for (id, supported) in [(u32::MAX, 1), (1, 0), (1, 8)] {
        assert!(NoteTarget::select(true, 1, 0, |_| Ok(note_port(id, supported, 1))).is_err());
    }
    assert_eq!(
        NoteTarget::select(false, 0, 0, |_| unreachable!()),
        Ok(None)
    );
}

#[test]
fn clap_ports_note_and_midi_records_preserve_all_sixteen_channels() {
    for channel in 0..16 {
        let mut members = shared::mpe::Members::default();
        for on in [1, 0] {
            let source = shared::Note {
                offset: 127,
                id: 37,
                key: 127,
                channel,
                velocity: 127,
                kind: on,
                ..Default::default()
            };
            let note = Note::new(42, &source);
            assert_eq!(
                (note.port_index, note.channel, note.note_id),
                (42, i16::from(channel), 37)
            );
            assert_eq!(
                (note.header.time, note.header.type_),
                (127, u16::from(1 - on))
            );
            let mut message = None;
            assert!(members.send(&[source], |offset, data| {
                message = Some(Midi::new(u16::MAX, offset, data));
            }));
            let midi = message.unwrap();
            let status = if on == 1 { 0x90 } else { 0x80 };
            assert_eq!(midi.port_index, u16::MAX);
            assert_eq!((midi.header.time, midi.header.type_), (127, 10));
            assert_eq!(midi.data, [status | channel, 127, 127]);
        }
    }
}

#[test]
fn mpe_clap_preserves_the_occurrence_and_native_expression_units() {
    let mut note = shared::Note {
        kind: shared::Note::ON,
        flags: shared::Note::AXES,
        offset: 37,
        id: 54321,
        key: 60,
        channel: 15,
        bend: -8192,
        pressure: 127,
        slide: 64,
        ..Default::default()
    };
    for kind in [shared::Note::ON, shared::Note::EXPRESSION] {
        note.kind = kind;
        let mut changes = Vec::new();
        abi::Expression::visit(9, &note, |e| {
            assert_eq!((e.header.type_, e.header.time), (4, 37));
            assert_eq!(
                (e.port_index, e.channel, e.key, e.note_id),
                (9, 15, 60, 54321)
            );
            changes.push((e.expression_id, e.value));
        });
        assert_eq!(changes, [(2, -2.), (6, 1.), (5, 64. / 127.)]);
    }
}
