//! Inspector snapshots contain only the small signal report and group totals.
use crate::tr;
use serde_json::Value;

pub(super) struct Details {
    signal: Value,
    generation: u64,
    arranged: u64,
    live: u64,
    misses: u64,
    late_frames: u64,
}

impl Details {
    pub(super) fn read(host: &Value, row: &Value) -> Option<Self> {
        if row["instrument"] != true || !row["signal"].is_object() {
            return None;
        }
        Some(Self {
            signal: row["signal"].clone(),
            generation: host["generation"].as_u64()?,
            arranged: host["queued_arrangement_note_ons"].as_u64()?,
            live: host["queued_live_note_ons"].as_u64()?,
            misses: host["misses"].as_u64()?,
            late_frames: host["late_output_frames"].as_u64()?,
        })
    }

    pub(super) fn lines(&self, zh: bool) -> Vec<String> {
        let t = |key| tr(zh, key);
        let s = &self.signal;
        let beat = |v: &Value| v.as_f64().map_or_else(|| "—".into(), |v| format!("{v:.3}"));
        let mut lines = vec![
            format!(
                "{} · {} {}",
                t(if s["playing"] == true {
                    "Playing"
                } else {
                    "Stopped"
                }),
                t("Beat"),
                beat(&s["beat"])
            ),
            format!(
                "{}  {}",
                t("Selected track"),
                s["selected_track"].as_str().unwrap_or("—")
            ),
        ];
        if s["selected_target"] == false {
            lines.push(t("For selected-track input, select an enabled source below. Selection does not affect arrangement playback."));
        }
        if s["looping"] == true {
            lines.push(format!(
                "{}  {} – {}",
                t("Loop"),
                beat(&s["loop_start"]),
                beat(&s["loop_end"])
            ));
        }
        for source in s["sources"].as_array().into_iter().flatten() {
            let id = source["track"].as_str().unwrap_or("—");
            let output = source["output"].as_str().unwrap_or("—");
            lines.push(format!(
                "{id} · {} {} · {} {} → {output} · {} dB",
                t(if source["live_channel_override"].is_number() {
                    "Part MIDI channel"
                } else {
                    "Arrangement MIDI channel"
                }),
                source["midi_channel"],
                t("Stereo pair"),
                source["output_pair"],
                source["gain_db"]
            ));
            if source["mute"] == true {
                lines.push(t("Unmute this source track."));
            } else if source["source_enabled"] == false || source["audible"] == false {
                lines.push(t("Check solo, downstream mutes and sends to the master."));
            } else if source["main_enabled"] == false {
                lines.push(t("Main route disabled. Check the active sends."));
            }
            lines.push(format!(
                "{} {} · {} {}",
                t("Arranged notes"),
                source["note_count"],
                t("At playhead"),
                source["notes_at_beat"]
            ));
            if source["note_count"] == 0 {
                lines.push(t("Add notes or send live input to this track."));
            } else if source["notes_in_loop"] == 0 {
                lines.push(t("No notes in this loop. Move the loop or turn it off."));
            } else if source["notes_at_beat"] == 0 {
                let next = &source["next_note_beat"];
                let (label, at) = if next.is_number() {
                    ("Next note at beat", next)
                } else {
                    ("First note at beat", &source["first_note_beat"])
                };
                lines.push(format!("{} {}", t(label), beat(at)));
            }
            if let Some(peak) = peak(&source["track_peaks"]) {
                lines.push(format!("{} {peak}", t("Track peak L/R")));
            }
        }
        if let Some(channels) = s["output_channels"].as_array() {
            let route = channels
                .iter()
                .map(Value::to_string)
                .collect::<Vec<_>>()
                .join(" / ");
            lines.push(format!("{} {route}", t("Device output channels")));
            if let Some(peak) = peak(&s["master_peaks"]) {
                lines.push(format!("{} {peak}", t("Master peak L/R")));
            }
        } else {
            lines.push(t("Output stream closed"));
        }
        if let Some(error) = s["audio_error"].as_str() {
            lines.push(t(error));
        }
        lines.push(format!(
            "{} {} · {} {} dB",
            t("Host generation"),
            self.generation,
            t("Master"),
            s["master_gain_db"]
        ));
        lines.push(format!(
            "{}  {} / {}",
            t("Queued note-ons · arrangement / live"),
            self.arranged,
            self.live
        ));
        lines.push(format!(
            "{} {} · {} {}",
            t("Group misses"),
            self.misses,
            t("Late output frames"),
            self.late_frames
        ));
        lines.push(t("Compare counters within this generation. Queued notes may still produce silence. Late instrument output is replaced by silence."));
        lines
    }
}

fn peak(value: &Value) -> Option<String> {
    Some(format!(
        "{:.4} / {:.4}",
        value[0].as_f64()?,
        value[1].as_f64()?
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn instrument_details_explain_the_gap_and_generation_without_claiming_delivery() {
        let host = json!({"generation":9,"queued_arrangement_note_ons":14,"queued_live_note_ons":0,"misses":24,"late_output_frames":400});
        let row = json!({"instrument":true,"signal":{"selected_track":"keys","selected_target":false,
            "playing":false,"beat":11.482,"master_gain_db":0,"sources":[{"track":"bass","midi_channel":1,
            "output_pair":1,"gain_db":0,"output":"@master","note_count":14,"notes_at_beat":0,"next_note_beat":12.0}]}});
        let details = Details::read(&host, &row).unwrap();
        let lines = details.lines(false).join("\n");
        assert!(lines.contains("11.482") && lines.contains("Next note at beat 12.000"));
        assert!(lines.contains("Group misses 24") && lines.contains("14 / 0"));
        assert!(lines.contains("Selection does not affect arrangement playback."));
        assert_ne!(tr(true, "Group misses"), "Group misses");
        assert!(
            details
                .lines(true)
                .iter()
                .any(|s| s.contains(&tr(true, "Group misses")))
        );
        assert!(Details::read(&host, &json!({"instrument":true})).is_none());
    }
}
