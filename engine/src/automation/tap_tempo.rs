//! Tap previews are session input. Only confirmation enters the project edit path.
use super::*;
use crate::model::TAP_TEMPO;
use input::{Sample, Trigger};

#[cfg(test)]
mod tests;

pub(super) fn descriptor() -> Value {
    json!({
        "id":TAP_TEMPO, "name":"Tap tempo", "handler":"tap_tempo", "kind":"builtin",
        "category":"Edit", "expose_to_mcp":true, "when":"hasProject",
        "permissions":["ui.read","actions.invoke"], "apply_permissions":["project.write"], "undo":"single_on_apply",
        "description":"Tap quarter notes using execute_action.window and input {time_us,source}. Preview 20 to 400 BPM, reset or apply once with the preview revision.",
        "inputSchema":{"type":"object","additionalProperties":false,"properties":{
            "mode":{"type":"string","enum":["tap","reset","status","apply"],"default":"tap"},
            "last_time_us":{"type":"integer","minimum":0,"description":"On apply, reject a preview changed since this tap."}
        }}
    })
}

fn estimate(samples: &VecDeque<Sample>) -> Option<f64> {
    let mut intervals: Vec<_> = samples
        .iter()
        .zip(samples.iter().skip(1))
        .map(|(a, b)| b.input.time_us - a.input.time_us)
        .collect();
    if intervals.is_empty() {
        return None;
    }
    // Trim one long and one short interval once there is enough evidence.
    intervals.sort_unstable();
    let trim = usize::from(intervals.len() >= 4);
    let kept = &intervals[trim..intervals.len() - trim];
    let bpm = 60_000_000.0 * kept.len() as f64 / kept.iter().sum::<u64>() as f64;
    Some((bpm * 100.0).round() / 100.0)
}

impl Session {
    pub(super) fn tap_tempo(
        &mut self,
        origin: &str,
        trigger: &Trigger,
        args: &Value,
        revision: Option<u64>,
    ) -> Outcome<Value> {
        registry::check_args(
            &self.automation.registry[TAP_TEMPO].info["inputSchema"],
            args,
        )?;
        let window = trigger
            .window
            .as_deref()
            .ok_or_else(|| invalid("Specify the tap window"))?;
        let mode = args["mode"].as_str().unwrap_or("tap");
        if mode != "apply" && args.get("last_time_us").is_some() {
            return Err(invalid("last_time_us is only valid on apply"));
        }
        if mode == "apply" && revision.is_none() {
            return Err(invalid("Apply requires the preview revision"));
        }
        let revision = revision.unwrap_or(self.doc.revision);
        let history = &mut self.automation.history;
        match mode {
            "tap" => {
                let sample = trigger
                    .sample
                    .ok_or_else(|| invalid("Tap requires input.time_us and input.source"))?;
                let samples = history.stream(origin, window, TAP_TEMPO, revision);
                if let Some(prev) = samples.back() {
                    let gap = sample
                        .input
                        .time_us
                        .checked_sub(prev.input.time_us)
                        .ok_or_else(|| invalid("Tap timestamps must increase"))?;
                    if gap > 3_000_000 {
                        samples.clear();
                    } else if gap < 150_000 {
                        return Err(invalid("Taps must be at least 150 ms apart"));
                    }
                }
                input::record(samples, sample)?;
            }
            "reset" => history.reset(origin, window, TAP_TEMPO),
            _ => {}
        }
        let samples = history.get(origin, window, TAP_TEMPO, revision);
        let bpm = samples.and_then(estimate);
        let last = samples.and_then(VecDeque::back).map(|s| s.input.time_us);
        let count = samples.map_or(0, VecDeque::len);
        if mode == "apply" {
            if args.get("last_time_us").is_some_and(|v| v.as_u64() != last) {
                return Err((
                    "conflict",
                    "The tap preview changed. Check the estimate before applying.".into(),
                ));
            }
            let tempo = bpm.ok_or_else(|| invalid("Tap at least twice before applying"))?;
            self.run_command(Command::SetTempo { revision, tempo })?;
            self.automation.history.reset(origin, window, TAP_TEMPO);
        }
        let result = json!({"id":TAP_TEMPO,"window":window,"mode":mode,"revision":self.doc.revision,
            "bpm":bpm,"count":count,"last_time_us":last});
        if mode != "status" {
            self.automation.emit(
                "action",
                origin,
                json!({"id":TAP_TEMPO,"state":"completed"}),
            );
        }
        Ok(result)
    }
}
