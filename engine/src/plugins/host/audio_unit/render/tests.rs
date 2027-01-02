//! A silent, in-memory implementation of the processing calls. No registry,
//! devices, plug-in binaries, dispatch queues or system Audio Unit instances.
use super::*;
use crate::plugins::host::shared::{Note, Point};
use std::cell::{Cell, RefCell};

#[derive(Default)]
struct Mock {
    calls: RefCell<Vec<(i64, u32, u32)>>,
    events: RefCell<Vec<(u32, [u8; 3])>>,
    edits: RefCell<Vec<(u32, f32)>>,
    reset: Cell<usize>,
    reject_reset: bool,
    reject_midi: bool,
    data: Option<Arc<Inputs>>,
    fault: u32,
}

impl Backend for Mock {
    fn parameter(&self, id: u32, value: f32) -> bool {
        self.edits.borrow_mut().push((id, value));
        true
    }
    fn midi(&self, data: [u8; 3], offset: u32) -> bool {
        self.events.borrow_mut().push((offset, data));
        !self.reject_midi
    }
    fn reset(&self) -> bool {
        self.reset.set(self.reset.get() + 1);
        !self.reject_reset
    }
    fn render(&self, t: &Time, bus: u32, n: u32, list: &mut List) -> Option<u32> {
        self.calls.borrow_mut().push((t.sample as i64, bus, n));
        assert_eq!(t.flags, 1);
        for p in &list.buffers[..list.count as usize] {
            assert_eq!(p.data.addr() % 16, 0);
            assert_eq!(p.bytes, n * 4);
        }
        if let Some(data) = &self.data {
            let cb = data.callback();
            let mut flags = 0;
            // SAFETY: use the same live planar output buffers as the callback destination.
            if unsafe { (cb.pull)(cb.context, &mut flags, t, bus, n, list) } != 0 {
                return None;
            }
        }
        match self.fault {
            1 => list.count += 1,
            2 => list.buffers[0].data = std::ptr::null_mut(),
            3 => list.buffers[0].bytes = 0,
            4 => unsafe {
                *list.buffers[0].data = f32::NAN;
            },
            5 => return None,
            6 => return Some(SILENCE),
            _ => {}
        }
        Some(0)
    }
}

fn processor(instrument: bool) -> Processor {
    Processor::new(
        std::ptr::null_mut(),
        0,
        instrument,
        instrument,
        Inputs::new(if instrument { &[] } else { &[2, 2, 1] }),
        Buses::default(),
        vec![2, 2, 1],
        vec![Range {
            id: 7,
            min: -1.,
            max: 1.,
            steps: 0,
            writable: true,
        }],
    )
}

fn packet() -> Box<Packet> {
    let mut p = Packet::allocate();
    p.block.frames = 8;
    p.block.continuous = 100;
    p
}

#[test]
fn sparse_buses_pull_original_input_at_each_automation_boundary() {
    let mut processor = processor(false);
    processor.buses = Buses {
        inputs: vec![2],
        outputs: vec![2],
    };
    let mock = Mock {
        data: Some(processor.inputs.clone()),
        ..Default::default()
    };
    let mut p = Packet::with_aux(1).unwrap();
    p.block.frames = 8;
    p.block.continuous = 100;
    for i in 0..8 {
        p.block.samples[i] = [i as f32, -1.];
        p.aux[0][i] = [2. * i as f32, 2.];
    }
    p.block.points = 3;
    for (point, (stage, offset, value)) in
        p.block
            .changes
            .iter_mut()
            .zip([(0, 5, 0.75), (1, 3, 0.), (0, 2, 0.25)])
    {
        *point = Point {
            id: 7,
            stage,
            offset,
            value,
        };
    }
    assert!(processor.run(&mut p, &mock));
    assert_eq!(*mock.edits.borrow(), [(7, -0.5), (7, 0.5)]);
    assert_eq!(
        *mock.calls.borrow(),
        [
            (100, 0, 2),
            (100, 2, 2),
            (102, 0, 3),
            (102, 2, 3),
            (105, 0, 3),
            (105, 2, 3)
        ]
    );
    for i in 0..8 {
        assert_eq!(p.block.samples[i], [i as f32, -1.]);
        assert_eq!(p.aux[0][i], [i as f32 + 1.; 2]);
    }
}

fn note(offset: u16) -> Note {
    Note {
        offset,
        id: 55,
        kind: Note::ON,
        key: 60,
        velocity: 99,
        channel: 3,
        ..Default::default()
    }
}

#[test]
fn midi_offsets_follow_splits_and_fixed_parts_retain_their_channel() {
    let mut proc = processor(true);
    let mock = Mock::default();
    let mut p = packet();
    p.block.points = 1;
    p.block.changes[0] = Point {
        id: 7,
        offset: 3,
        value: 0.5,
        stage: 0,
    };
    p.block.count = 2;
    p.block.notes[0] = Note {
        flags: Note::FIXED,
        ..note(2)
    };
    p.block.notes[1] = Note {
        kind: Note::OFF,
        velocity: 0,
        ..note(7)
    };
    assert!(proc.run(&mut p, &mock));
    assert_eq!(
        *mock.events.borrow(),
        [(2, [0x93, 60, 99]), (4, [0x83, 60, 0])]
    );
    assert_eq!(mock.reset.get(), 0);
}

#[test]
fn discontinuity_releases_expressive_notes_pedals_and_tails_before_reuse() {
    let mut proc = processor(true);
    let mock = Mock::default();
    let mut p = packet();
    p.block.count = 1;
    p.block.notes[0] = Note {
        flags: Note::AXES,
        slide: 20,
        pressure: 100,
        ..note(0)
    };
    assert!(proc.run(&mut p, &mock));
    p.block.continuous += 20;
    assert!(proc.run(&mut p, &mock));
    let events = mock.events.borrow();
    let off = events.iter().position(|e| e.1 == [0x81, 60, 0]).unwrap();
    let on = events.iter().rposition(|e| e.1 == [0x91, 60, 99]).unwrap();
    assert!(off < on);
    for channel in 0..16 {
        for cc in [64, 66, 123, 120] {
            assert!(events[off..on].contains(&(0, [0xb0 | channel, cc, 0])));
        }
    }
    assert_eq!(mock.reset.get(), 1);
}

#[test]
fn reset_or_release_failure_is_sticky_even_if_the_next_block_is_valid() {
    for reject_reset in [true, false] {
        let mut proc = processor(true);
        let mock = Mock {
            reject_reset,
            reject_midi: !reject_reset,
            ..Default::default()
        };
        proc.silence(&mock);
        assert_eq!(mock.reset.get(), 1);
        assert!(!proc.ready() && !proc.run(&mut packet(), &mock));
        assert!(mock.calls.borrow().is_empty());
    }
}

#[test]
fn invalid_render_descriptors_samples_and_status_cannot_reach_the_engine() {
    for fault in 1..=5 {
        let mut proc = processor(false);
        assert!(!proc.run(
            &mut packet(),
            &Mock {
                fault,
                ..Default::default()
            }
        ));
        assert!(!proc.ready());
    }
    let mut proc = processor(false);
    let mut p = packet();
    p.block.samples[0] = [1.; 2];
    let mock = Mock {
        fault: 6,
        data: Some(proc.inputs.clone()),
        ..Default::default()
    };
    assert!(proc.run(&mut p, &mock));
    assert_eq!(p.block.samples[0], [0.; 2]);
}

#[test]
fn input_pull_handles_borrowed_mono_and_rejects_out_of_window_requests() {
    let inputs = Inputs::new(&[1]);
    let cb = inputs.callback();
    let mut p = packet();
    p.block.samples[2] = [1., 0.5];
    assert!(inputs.prepare(&p, &Buses::default(), false));
    inputs.window.lock().unwrap().len = 8;
    let mut list = List {
        count: 1,
        buffers: [Buffer {
            channels: 1,
            ..Default::default()
        }; 2],
    };
    let mut flags = 0;
    // SAFETY: live callback context and a single valid mono buffer.
    unsafe {
        assert_eq!(
            (cb.pull)(cb.context, &mut flags, &Time::new(2), 0, 2, &mut list),
            0
        );
        assert_eq!(*list.buffers[0].data, 0.75);
        assert_eq!(list.buffers[0].bytes, 8);
        assert_ne!(
            (cb.pull)(cb.context, &mut flags, &Time::new(7), 0, 2, &mut list),
            0
        );
    }
    assert!(!inputs.ready());
}

#[test]
fn unknown_parameters_unordered_notes_and_missing_routes_fail_before_render() {
    let mock = Mock::default();
    let mut p = packet();
    p.block.points = 1;
    assert!(!processor(true).run(&mut p, &mock));
    p.block.points = 0;
    p.block.count = 2;
    p.block.notes[0] = note(3);
    p.block.notes[1] = note(2);
    assert!(!processor(true).run(&mut p, &mock));
    let mut proc = processor(false);
    proc.buses.inputs.push(2);
    assert!(!proc.run(&mut p, &mock));
    assert!(mock.calls.borrow().is_empty());
}
