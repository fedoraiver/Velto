//! Synthetic positions and MIDI data only. No transport, input or take
//! commands are dispatched. The only project writes are ordinary text edits.
use super::*;
use crate::model::{BeatRange, Document, live::Overlap};
use crate::session::count_in::CountIn;
use timeline::{Map, Stamp};

fn document() -> Document {
    Document {
        file: "memory.velto".into(),
        revision: 1,
        project: Some(crate::format::parse(PROJECT).unwrap()),
        error: None,
        source: PROJECT.into(),
    }
}

fn metadata(doc: &Document, beat: f64, overlap: Overlap) -> Take {
    let targets =
        serde_json::from_value(json!([{"track":"keys","clip_uid":"keys:first"}])).unwrap();
    Take::arm(doc, targets, beat, overlap, None, 0).unwrap()
}

fn simulated(mut packet: Value) -> MidiInput {
    packet.as_object_mut().unwrap().remove("time_us");
    let message: MidiInput = serde_json::from_value(packet).unwrap();
    message.validate().unwrap();
    message
}

fn key() -> MidiInput {
    let mut packet = chord(0);
    packet["notes"] = json!([60]);
    simulated(packet)
}

#[test]
fn count_in_uses_absolute_ticks_before_zero_and_across_meter_and_ramp() {
    let project = document().project.unwrap();
    for rate in [44_100., 1_000_000.] {
        let lead = CountIn::new(&project, 0., 4, rate).unwrap();
        assert_eq!(lead.duration(), 2 * rate as u64);
        assert_eq!(lead.remaining(0), 4);
        assert_eq!(lead.remaining(rate as u64), 2);
        assert_eq!(lead.remaining(lead.duration() - 1), 1);
        assert_eq!(lead.remaining(lead.duration()), 0);
        let shifted = CountIn::new(&project, 5.25, 3, rate).unwrap();
        let tick = |beat| project.frame_at(beat, rate);
        assert_eq!(shifted.duration(), tick(5.25) - tick(2.25));
        let boundary = tick(4.25) - tick(2.25);
        assert_eq!(shifted.remaining(boundary - 1), 2);
        assert_eq!(shifted.remaining(boundary), 1);
    }
    assert_eq!(CountIn::new(&project, 0., 0, 1e6).unwrap().duration(), 0);
    assert!(CountIn::new(&project, 1., 32, 1e6).is_ok());
    assert!(CountIn::new(&project, 1., 33, 1e6).is_err());
}

#[test]
fn elapsed_ticks_fold_at_the_exact_loop_end_and_bound_expansion() {
    let doc = document();
    let project = doc.project.as_ref().unwrap();
    let region = BeatRange { start: 2., end: 5. };
    let map = Map {
        project,
        beat: 3.25,
        region: Some(region),
    };
    let tick = |beat| project.frame_at(beat, 1e6);
    let first = tick(5.) - tick(3.25);
    let width = tick(5.) - tick(2.);
    assert_eq!(map.resolve(Stamp::Elapsed(first - 1)).pass, 0);
    let start = map.resolve(Stamp::Elapsed(first));
    assert_eq!((start.beat, start.pass), (2., 1));
    let end = map.resolve(Stamp::Elapsed(first + 2 * width));
    assert_eq!(
        start.split(end, region, 2).unwrap(),
        vec![BeatRange { start: 0., end: 3. }; 2]
    );
    assert!(
        start
            .split(map.resolve(Stamp::Elapsed(u64::MAX)), region, 8192)
            .is_err()
    );
    let mut data = metadata(&doc, 3.25, Overlap::Merge);
    for bad in [
        BeatRange { start: 4., end: 5. },
        BeatRange {
            start: 2.,
            end: 3.25,
        },
        BeatRange {
            start: 3.25,
            end: 3.2500000001,
        },
        BeatRange {
            start: -1.,
            end: 99.,
        },
    ] {
        assert!(data.timing(project, 0, Some(bad), None).is_err());
    }
}

#[test]
fn folded_midi_preserves_passes_and_same_beat_control_order_in_one_text_edit() {
    let (_dir, mut session) = fixture();
    let project = session.project().unwrap();
    let mut data = metadata(&session.doc, 5.5, Overlap::Merge);
    data.timing(project, 1, Some(BeatRange { start: 4., end: 6. }), None)
        .unwrap();
    data.input(&key(), 499_999);
    assert_eq!(data.status(project, 499_999)["messages"], 0);
    assert_eq!(data.status(project, 500_000)["count_in_remaining"], 0);
    data.input(&key(), 500_000);
    for (time, value) in [(500_000, 20), (750_000, 30), (1_750_000, 40)] {
        data.input(&simulated(cc(0, 1, value)), time);
    }
    let (edits, controls) = data
        .edits(project, None, 1_875_000, &Default::default())
        .unwrap();
    assert_eq!((edits.len(), controls), (4, 3));
    for (edit, (beat, length)) in edits.iter().zip([(5.5, 0.5), (4., 2.), (4., 0.25)]) {
        assert_eq!(edit["start"], beat);
        assert_eq!(edit["length"], length);
    }
    let result = session
        .transaction(session.doc.revision, edits, false)
        .unwrap();
    let p = session.project().unwrap();
    let (instance, source) = p.curves.active("midi:keys:4:cc:1", 4.).unwrap();
    assert_eq!(source.event_count(), 3);
    assert_eq!(instance.at(source, 4.), Some(40.));
    assert_eq!(instance.at(source, 5.75), Some(20.));
    assert_eq!(p.tracks[0].clips[0].notes.len(), 6);
    assert_eq!(p.tracks[0].clips[1].notes.len(), 3);
    assert_eq!(session.undo.len(), 1);
    ok(
        &mut session,
        1,
        json!({"op":"undo","revision":result["revision"]}),
    );
    assert_eq!(session.read().unwrap(), PROJECT);
}

fn position(beat: f64, pass: u64) -> Position {
    Position {
        beat,
        pass,
        region: Some(BeatRange { start: 0., end: 2. }),
    }
}

#[test]
fn simulated_pause_seek_and_stop_close_releases_and_sort_replacement_masks() {
    let doc = document();
    let project = doc.project.as_ref().unwrap();
    let mut data = metadata(&doc, 1.5, Overlap::Replace);
    data.timing(
        project,
        1,
        None,
        Some(Follow {
            cursor: position(1.5, 5),
            remaining: 1.,
            playing: false,
            ready: false,
        }),
    )
    .unwrap();
    assert_eq!(data.status(project, 0)["waiting"], true);
    data.input(&key(), 0);
    data.transition(position(1.5, 5), true, false);
    data.follow.as_mut().unwrap().advance(position(0., 6));
    data.input(&key(), 1);
    assert_eq!(data.status(project, 1)["notes"], 0);
    data.transition(position(0., 6), false, false);
    data.transition(position(0.75, 6), true, false);
    assert_eq!(data.status(project, 2)["count_in_remaining"], 1);
    data.follow.as_mut().unwrap().advance(position(1.25, 6));
    data.input(&key(), 3);
    let mut cc = cc(0, 11, 93);
    cc["release_value"] = json!(0);
    data.input(&simulated(cc), 4);
    data.follow.as_mut().unwrap().advance(position(1.75, 6));
    data.transition(position(0.25, 6), true, false);
    assert_eq!(data.status(project, 5)["controls"], 2);
    data.input(&key(), 6);
    data.follow.as_mut().unwrap().advance(position(0.75, 6));
    data.transition(position(0., 6), false, true);
    data.input(&key(), 7);
    assert_eq!(data.status(project, 7)["ready"], true);
    assert_eq!(data.status(project, 7)["current_beat"], 0.75);
    let (edits, controls) = data.edits(project, None, 8, &Default::default()).unwrap();
    assert_eq!((edits.len(), controls), (4, 2));
    assert_eq!(edits[0]["start"], 1.25);
    assert_eq!(edits[1]["start"], 0.25);
    assert!(edits[..2].iter().all(|edit| edit["length"] == 0.5));
    assert_eq!(edits[2]["note_ids"].as_array().unwrap().len(), 2);
    let lane = &edits[3]["changes"][1]["instance"];
    assert_eq!(lane["start"], 1.25);
    assert_eq!(lane["length"], 0.5);
}

#[test]
fn report_end_freezes_metadata_and_lost_clock_invalidates_only_followers() {
    let doc = document();
    let project = doc.project.as_ref().unwrap();
    let mut takes = Recordings::default();
    for id in 1..=3 {
        let mut data = metadata(&doc, 1., Overlap::Merge);
        if id != 3 {
            data.follow = Some(Follow {
                cursor: position(1., 0),
                remaining: 0.,
                playing: id == 1,
                ready: false,
            });
        }
        takes.active.insert(id, data);
    }
    takes.observe(
        &Status {
            beat: 2.,
            ..Default::default()
        },
        project.beats(),
        0,
    );
    takes.lost_transport();
    assert_eq!(takes.active[&1].status(project, 1)["ready"], true);
    assert!(takes.active[&1].status(project, 1)["error"].is_null());
    assert!(takes.active[&2].status(project, 1)["error"].is_string());
    assert!(takes.active[&3].status(project, 1)["error"].is_null());
    takes.disconnect(2);
    assert!(!takes.active.contains_key(&2));
    takes.clear();
    assert!(takes.active.is_empty());
}

#[test]
fn describe_exposes_timing_fields_only_on_the_expected_commands() {
    let catalog = crate::api::describe();
    for op in ["audio_recording", "midi_recording"] {
        let tool = catalog["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == op)
            .unwrap();
        let args = &tool["inputSchema"]["properties"];
        assert_eq!(args["count_in_beats"]["maximum"].as_f64(), Some(32.));
        assert_eq!(
            args.get("follow_transport").is_some(),
            op == "midi_recording"
        );
        assert_eq!(args.get("loop_range").is_some(), op == "midi_recording");
    }
}
