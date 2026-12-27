//! Client timestamps and engine receipt times have independent monotonic origins.
use super::*;
use serde::Serialize;

const STREAMS: usize = 128;
const SAMPLES: usize = 9;
const IDLE_SECS: u64 = 30;

#[derive(Clone, Copy, Serialize)]
pub(super) struct Sample {
    #[serde(flatten)]
    pub input: api::ActionInput,
    received_us: u64,
}

pub(super) struct Trigger {
    pub window: Option<String>,
    pub sample: Option<Sample>,
}

impl Trigger {
    pub fn new(
        window: Option<String>,
        ui: Option<&Value>,
        input: Option<api::ActionInput>,
        started: Instant,
    ) -> Outcome<Self> {
        let view = ui.and_then(|v| v["window"].as_str());
        if let (Some(target), Some(view)) = (window.as_deref(), view)
            && target != view
        {
            return Err(invalid(
                "The input window does not match the desktop snapshot",
            ));
        }
        let window = window.or_else(|| view.map(str::to_owned));
        if window
            .as_ref()
            .is_some_and(|w| w.trim().is_empty() || w.len() > 128)
            || (input.is_some() && window.is_none())
        {
            return Err(invalid("Expected a window ID of 1 to 128 bytes"));
        }
        let sample = input.map(|input| Sample {
            input,
            received_us: started.elapsed().as_micros() as u64,
        });
        Ok(Self { window, sample })
    }
}

struct Stream {
    origin: String,
    window: String,
    id: String,
    updated: Instant,
    revision: u64,
    samples: VecDeque<Sample>,
}

#[derive(Default)]
pub(super) struct History(VecDeque<Stream>);

impl History {
    pub fn get(
        &self,
        origin: &str,
        window: &str,
        id: &str,
        revision: u64,
    ) -> Option<&VecDeque<Sample>> {
        self.0
            .iter()
            .find(|s| {
                s.origin == origin
                    && s.window == window
                    && s.id == id
                    && s.revision == revision
                    && s.updated.elapsed().as_secs() < IDLE_SECS
            })
            .map(|s| &s.samples)
    }

    pub fn reset(&mut self, origin: &str, window: &str, id: &str) {
        self.0
            .retain(|s| s.origin != origin || s.window != window || s.id != id);
    }

    pub fn stream(
        &mut self,
        origin: &str,
        window: &str,
        id: &str,
        revision: u64,
    ) -> &mut VecDeque<Sample> {
        self.0
            .retain(|s| s.revision == revision && s.updated.elapsed().as_secs() < IDLE_SECS);
        let index = self
            .0
            .iter()
            .position(|s| s.origin == origin && s.window == window && s.id == id);
        let mut stream = match index {
            Some(i) => self.0.remove(i).unwrap(),
            None => {
                if self.0.len() == STREAMS {
                    self.0.pop_front();
                }
                Stream {
                    origin: origin.to_owned(),
                    window: window.to_owned(),
                    id: id.to_owned(),
                    updated: Instant::now(),
                    revision,
                    samples: VecDeque::new(),
                }
            }
        };
        stream.updated = Instant::now();
        self.0.push_back(stream);
        &mut self.0.back_mut().unwrap().samples
    }
}

pub(super) fn record(samples: &mut VecDeque<Sample>, sample: Sample) -> Outcome<()> {
    if samples
        .back()
        .is_some_and(|s| s.input.time_us >= sample.input.time_us)
    {
        return Err(invalid(
            "Input timestamps must increase within a window and action",
        ));
    }
    if samples.len() == SAMPLES {
        samples.pop_front();
    }
    samples.push_back(sample);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_samples_and_streams_expire_without_a_timer() {
        let mut history = History::default();
        let sample = |time_us| Sample {
            input: api::ActionInput {
                time_us,
                source: api::InputSource::Client,
            },
            received_us: 0,
        };
        for t in 0..12 {
            record(history.stream("cli", "main", "a", 1), sample(t)).unwrap();
        }
        let samples = history.get("cli", "main", "a", 1).unwrap();
        assert_eq!(samples.len(), SAMPLES);
        assert_eq!(samples[0].input.time_us, 3);
        history.0[0].updated -= std::time::Duration::from_secs(IDLE_SECS);
        assert!(history.get("cli", "main", "a", 1).is_none());
        for i in 0..=STREAMS {
            record(history.stream("cli", &i.to_string(), "a", 1), sample(1)).unwrap();
        }
        assert_eq!(history.0.len(), STREAMS);
        assert!(history.get("cli", "0", "a", 1).is_none());
        assert!(history.get("cli", "1", "a", 2).is_none());
    }
}
