//! Only the final visible interactive pass can advance the observation.
//! An upload is not proof of screen presentation. Even a changed publication
//! after a queued input could be an unrelated vendor animation.
use super::Input;
#[cfg(windows)]
use crate::wrapper::Wrapper;
use velto_protocol::editor_timeline::{Span, Stage, Trace};

#[cfg(windows)]
impl Wrapper {
    pub(crate) fn trace_open(&mut self, id: &str, generation: u64, trace: Trace) {
        if let Some(view) = self.views.get_mut(id)
            && view.generation == generation
            && view.texture.live.is_none()
        {
            view.texture.timeline = Observation {
                trace,
                ..Observation::default()
            };
        }
    }
}

#[derive(Default)]
pub(super) struct Observation {
    trace: Trace,
    pub(super) painted: bool,
    submitted: bool,
    first: bool,
    after: Option<u64>,
}

impl Observation {
    pub(super) fn retire(&mut self) {
        self.painted = false;
        if self.first {
            // Never pair a gesture with pixels from a replacement stream.
            *self = Self::default();
        }
    }

    pub(super) fn stream(&mut self, created: bool, [width, height]: [u32; 2]) {
        if created {
            self.trace
                .value(Stage::StreamBytes, u64::from(width) * u64::from(height) * 4);
        } else {
            self.trace.mark(Stage::Failed);
            *self = Self::default();
        }
    }

    pub(super) fn submission(&mut self, bytes: usize) -> Option<Span> {
        if self.submitted || !self.trace.enabled() {
            return None;
        }
        self.submitted = true;
        self.trace.value(Stage::UploadBytes, bytes as u64);
        if bytes == 0 {
            // WGC validated one BGRA pixel even on the shared GPU path.
            self.trace.value(Stage::SampleReadbackBytes, 4);
        }
        Some(self.trace.span(Stage::TextureSubmit))
    }

    pub(super) fn frame(&mut self, sequence: u64) {
        if !std::mem::take(&mut self.painted) || !self.trace.enabled() || sequence == 0 {
            return;
        }
        if !self.first {
            self.first = true;
            self.trace.mark(Stage::FirstFrame);
        } else if self.after.is_some_and(|before| sequence > before) {
            self.trace.mark(Stage::LaterFrame);
            *self = Self::default();
        }
    }

    pub(super) fn wants_input(&self, kind: u8) -> bool {
        self.first
            && self.after.is_none()
            && matches!(
                kind,
                Input::DOWN
                    | Input::DOUBLE
                    | Input::WHEEL
                    | Input::HORIZONTAL
                    | Input::KEY_DOWN
                    | Input::CHAR
            )
    }

    pub(super) fn accept(&mut self, sequence: u64) {
        self.after = Some(sequence);
        self.trace.mark(Stage::InputQueued);
    }
}

#[test]
fn editor_timeline_requires_a_displayed_stream_and_an_intentional_input() {
    let mut observation = Observation::default();
    assert!(!observation.wants_input(Input::DOWN));
    observation.first = true;
    for kind in [Input::MOVE, Input::LEAVE, Input::MODIFIERS, Input::UP] {
        assert!(!observation.wants_input(kind));
    }
    assert!(observation.wants_input(Input::DOWN));
    observation.accept(9);
    assert!(!observation.wants_input(Input::KEY_DOWN));
    observation.retire();
    assert!(!observation.first && observation.after.is_none());
}
