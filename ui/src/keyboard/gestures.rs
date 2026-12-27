//! Advance held keys using the viewport's input clock. No worker, polling
//! loop or audio connection is needed for a layer change.
use super::*;
use crate::actions::TapHold;

pub(super) struct Tap {
    pub deadline: f64,
    pub binding: Binding,
    pub settings: TapHold,
}

impl Tap {
    pub fn release(mut self, context: &Value) -> Option<Binding> {
        if conditions::evaluate(&self.binding.when, context) != Ok(true) {
            return None;
        }
        self.binding.trigger = Trigger::Release;
        Some(self.binding)
    }
}

impl Window {
    pub(super) fn has_once(&self) -> bool {
        self.stack.iter().any(|e| e.mode == Mode::Once)
    }

    pub(super) fn finish_once(&mut self) {
        self.stack.retain(|e| e.mode != Mode::Once);
    }
}

impl Keyboard {
    pub fn finish_once(&mut self, window: &str) {
        if let Some(w) = self.windows.get_mut(window) {
            w.finish_once();
        }
    }

    pub fn next_hold(&self, window: &str, time: f64) -> Option<Duration> {
        self.windows
            .get(window)?
            .held
            .values()
            .filter_map(|h| h.tap.as_ref())
            .map(|tap| Duration::from_secs_f64((tap.deadline - time).max(0.)))
            .min()
    }

    pub fn advance_holds(&mut self, d: &Desktop, context: &Value, time: f64, other_key: bool) {
        let Some(w) = context["window"]
            .as_str()
            .and_then(|id| self.windows.get_mut(id))
        else {
            return;
        };
        let mut due = vec![];
        for (&key, held) in &mut w.held {
            if let Some(tap) = &held.tap
                && (time >= tap.deadline || other_key && tap.settings.on_other_key)
            {
                due.push((key, held.tap.take().unwrap()));
            }
        }
        // Several thresholds can elapse between frames. Resolve in deadline
        // order with a deterministic tie break independent of the hash table.
        due.sort_by(|(a, x), (b, y)| x.deadline.total_cmp(&y.deadline).then(a.cmp(b)));
        for (key, tap) in due {
            if conditions::evaluate(&tap.binding.when, context) == Ok(true) {
                let hold = Binding {
                    command: "layer.hold".into(),
                    args: json!({"layer":tap.settings.layer}),
                    ..Default::default()
                };
                w.switch(d, &hold, key, context);
            }
        }
    }
}
