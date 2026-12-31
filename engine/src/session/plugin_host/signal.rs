//! Read-only evidence from the current project and the last transport report.
//! Note spans describe the score before sustain, voice admission and latency.
use crate::model::{Project, Routing, Status, Track};
use serde_json::{Value, json};
use std::collections::HashMap;

pub(super) fn annotate(status: &mut Value, project: &Project, state: &Status) {
    let Some(hosts) = status["hosts"].as_array_mut() else {
        return;
    };
    if !hosts
        .iter()
        .any(|h| h["instances"][0]["instrument"] == true)
    {
        return;
    }
    let routing = match project.routing() {
        Ok(routing) => routing,
        Err((_, error)) => {
            status["routing_error"] = json!(error);
            return;
        }
    };
    let tracks: HashMap<_, _> = project
        .tracks
        .iter()
        .enumerate()
        .map(|(i, t)| (t.id.as_str(), i))
        .collect();
    let any_solo = project.tracks.iter().any(|t| t.solo);
    let loop_end = if state.loop_end == 0. {
        project.beats()
    } else {
        state.loop_end
    };
    for host in hosts {
        let Some(&owner) = host["track"].as_str().and_then(|id| tracks.get(id)) else {
            continue;
        };
        // Only the first slot can be an instrument. A VST2 instrument can also take audio.
        let Some(row) = host["instances"].get_mut(0) else {
            continue;
        };
        if row["instrument"] != true {
            continue;
        }
        let Some(device) = project.tracks[owner]
            .inserts
            .first()
            .and_then(|s| s.device.as_ref())
            .filter(|d| row["instance"] == d.instance_id)
        else {
            continue;
        };
        let enabled = !device.bypassed && routing.required_inserts[owner] > 0;
        let mut sources = Vec::new();
        let mut selected_target = false;
        let mut add = |i: usize, part_channel: Option<u8>, pair: u32| {
            let track = &project.tracks[i];
            let selected = state.track.as_ref() == Some(&track.id);
            selected_target |= selected && enabled && routing.sources[i];
            sources.push(source(
                track,
                i,
                &routing,
                state,
                loop_end,
                part_channel,
                pair,
            ));
        };
        let mut parts = project
            .instrument_parts
            .iter()
            .filter(|part| part.instance == device.instance_id)
            .peekable();
        if parts.peek().is_none() {
            add(owner, None, 1);
        } else {
            for part in parts {
                if let Some(&i) = tracks.get(part.track.as_str()) {
                    add(i, Some(part.midi_channel), part.output);
                }
            }
        }
        row["signal"] = json!({
            "selected_track":state.track, "selected_target":selected_target,
            "beat":state.beat, "playing":state.playing, "looping":state.looping,
            "loop_start":state.loop_start, "loop_end":loop_end,
            "insert_enabled":enabled, "any_solo":any_solo, "sources":sources,
            "master_gain_db":state.master_gain, "master_peaks":state.peaks,
            "output_channels":state.devices.output.as_ref().map(|o| &o.route),
            "audio_error":state.audio_error,
        });
    }
}

fn source(
    track: &Track,
    i: usize,
    routing: &Routing,
    state: &Status,
    loop_end: f64,
    part_channel: Option<u8>,
    pair: u32,
) -> Value {
    let (mut count, mut here, mut in_loop) = (0usize, 0usize, 0usize);
    let (mut first, mut next, mut last) = (None::<f64>, None::<f64>, None::<f64>);
    let mut previous_end: Option<f64> = None;
    for clip in &track.clips {
        for note in &clip.notes {
            let start = clip.start + note.start;
            let end = start + note.length;
            count += 1;
            first = Some(first.map_or(start, |v| v.min(start)));
            last = Some(last.map_or(end, |v| v.max(end)));
            if start > state.beat {
                next = Some(next.map_or(start, |v| v.min(start)));
            } else if state.beat < end {
                here += 1;
            } else {
                previous_end = Some(previous_end.map_or(end, |v| v.max(end)));
            }
            if start < loop_end && end > state.loop_start {
                in_loop += 1;
            }
        }
    }
    let edges = &routing.edges[i];
    let sends: Vec<_> = track.sends.iter().zip(&edges[1..]).map(|(send, edge)| {
        json!({"id":send.id,"tap":send.tap,"target":send.target,"gain_db":send.gain_db,"enabled":edge.enabled})
    }).collect();
    json!({
        "track":track.id, "midi_channel":part_channel.or(track.midi_channel).unwrap_or(1),
        "live_channel_override":part_channel, "output_pair":pair,
        "source_enabled":routing.sources[i], "audible":routing.channels[i],
        "mute":track.mute, "solo":track.solo, "gain_db":track.gain_db, "pan":track.pan,
        "output":track.output.as_deref().unwrap_or("@master"), "main_enabled":edges[0].enabled,
        "sends":sends, "track_peaks":state.track_peaks.get(i),
        "note_count":count, "notes_at_beat":here, "first_note_beat":first,
        "previous_note_end_beat":previous_end, "next_note_beat":next,
        "last_note_end_beat":last, "notes_in_loop":state.looping.then_some(in_loop)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> Project {
        crate::format::parse(
            r#"velto 1
title "Signal"
tempo 120
meter 4/4
bars 4
pattern a beats 4
  note 1:1 C2 0.5
  note 1:1.5 D2 0.5
  note 1:2 E2 0.5
  note 1:2.5 F2 0.5
  note 1:3 G2 0.5
  note 1:3.5 A2 0.5
  note 1:4 B2 1
end
pattern b beats 2.75
  note 1:1 C2 0.25
  note 1:1.25 D2 0.25
  note 1:1.5 E2 0.5
  note 1:2 F2 0.5
  note 1:2.5 G2 0.5
  note 1:3 A2 0.5
  note 1:3.5 B2 0.25
end
track keys "Keys"
end
track bass "Bass"
  insert synth 0
  clip first 2:3.75 a
  clip second 4:1 b
  output bus
end
track bus "Bus"
end
plugin_device inst bass synth vst3 0123456789ABCDEF0123456789ABCDEF - on
finish"#,
        )
        .unwrap()
    }

    fn signal(project: &Project, state: &Status) -> Value {
        let mut status = json!({"hosts":[{"track":"bass","generation":7,"misses":24,
            "instances":[{"instance":"inst","instrument":true},{"instance":"fx","instrument":false}]}]});
        annotate(&mut status, project, state);
        assert_eq!(status["hosts"][0]["misses"], 24);
        let rows = &status["hosts"][0]["instances"];
        assert!(rows[1].get("signal").is_none());
        rows[0]["signal"].clone()
    }

    #[test]
    fn instrument_signal_separates_selection_score_gaps_and_transport() {
        let mut project = project();
        let mut state = Status {
            track: Some("keys".into()),
            beat: 11.482,
            ..Default::default()
        };
        let snapshot = signal(&project, &state);
        assert_eq!(snapshot["selected_track"], "keys");
        assert_eq!(snapshot["selected_target"], false);
        assert_eq!(snapshot["playing"], false);
        let source = &snapshot["sources"][0];
        assert_eq!(source["note_count"], 14);
        assert_eq!(source["first_note_beat"], 6.75);
        assert_eq!(source["last_note_end_beat"], 14.75);
        assert_eq!(source["notes_at_beat"], 0);
        assert_eq!(source["previous_note_end_beat"], 10.75);
        assert_eq!(source["next_note_beat"], 12.);
        assert!(source["live_channel_override"].is_null());
        assert_eq!(source["output"], "bus");
        assert_eq!(source["main_enabled"], true);
        assert_eq!(source["source_enabled"], true);
        assert!(source["track_peaks"].is_null());
        state.playing = true;
        for (beat, count) in [(6.75, 1), (7.25, 1), (10.75, 0), (12., 1), (14.75, 0)] {
            state.beat = beat;
            assert_eq!(
                signal(&project, &state)["sources"][0]["notes_at_beat"],
                count
            );
        }
        state.track = Some("bass".into());
        state.looping = true;
        state.loop_start = 10.75;
        state.loop_end = 12.;
        assert_eq!(signal(&project, &state)["sources"][0]["notes_in_loop"], 0);
        assert_eq!(signal(&project, &state)["selected_target"], true);
        project.tracks[2].mute = true;
        let muted = signal(&project, &state);
        assert_eq!(muted["selected_target"], false);
        assert_eq!(muted["insert_enabled"], false);
        assert_eq!(muted["sources"][0]["audible"], false);
        assert_eq!(muted["sources"][0]["mute"], false);
    }

    #[test]
    fn instrument_signal_follows_soloed_part_return() {
        let mut p = project();
        p.tracks[1].sends = serde_json::from_value(json!([
            {"id":"part_aux","tap":"synth:4294967294","target":"keys","gain_db":0}
        ]))
        .unwrap();
        p.instrument_parts = serde_json::from_value(json!([
            {"id":"main","instance":"inst","track":"bass","name":"Bass","midi_channel":2,"output":1},
            {"id":"aux","instance":"inst","track":"keys","name":"Keys","midi_channel":16,"output":u32::MAX}
        ])).unwrap();
        p.tracks[0].solo = true;
        let state = Status {
            track: Some("keys".into()),
            ..Default::default()
        };
        let s = signal(&p, &state);
        assert_eq!(s["selected_target"], true);
        assert_eq!(s["insert_enabled"], true);
        assert_eq!(s["sources"][0]["source_enabled"], false);
        assert_eq!(s["sources"][0]["sends"][0]["enabled"], true);
        assert_eq!(s["sources"][1]["midi_channel"], 16);
        assert_eq!(s["sources"][1]["live_channel_override"], 16);
        assert_eq!(s["sources"][1]["output_pair"], u32::MAX);
        assert_eq!(s["sources"][1]["note_count"], 0);
        assert!(s["sources"][1]["next_note_beat"].is_null());
    }
}
