//! Shared desktop/worker transport policy. No window or vendor API calls.
use std::time::{Duration, Instant};
use velto_protocol::editor_surface::EditorStream;

pub const HANDOFF: Duration = Duration::from_secs(4);

/// Static editors need not emit duplicate frames. A capture that never
/// starts, or stops advancing through repeated interactions, cannot be trusted
/// to show the result of a gesture. Time spent on hidden tabs does not count.
#[derive(Default)]
pub struct FrameWatch {
    last: u64,
    waiting: Option<std::time::Instant>,
    repeated: bool,
}

impl FrameWatch {
    pub fn responsive(
        &mut self,
        now: std::time::Instant,
        sequence: u64,
        interacting: bool,
    ) -> bool {
        if self.last != sequence {
            self.last = sequence;
            self.waiting = None;
            self.repeated = false;
        }
        if sequence == 0 || interacting {
            if sequence != 0
                && !self.repeated
                && self
                    .waiting
                    .is_some_and(|t| now.duration_since(t) >= std::time::Duration::from_secs(3))
            {
                self.waiting = None;
            }
            self.repeated |= self.waiting.is_some();
            self.waiting.get_or_insert(now);
        }
        self.waiting.is_none_or(|since| {
            (sequence != 0 && !self.repeated)
                || now.duration_since(since) < std::time::Duration::from_secs(3)
        })
    }
}

/// The transport carries semantic events only. A captured pointer may
/// leave the client, but a new gesture must begin inside its own editor.
#[cfg(any(test, target_os = "macos"))]
pub fn accepts(
    event: velto_local::editor::Input,
    [w, h]: [u32; 2],
    held: bool,
    focused: bool,
) -> bool {
    use velto_local::editor::Input;
    let Input {
        kind,
        code,
        modifiers,
        x,
        y,
    } = event;
    let allowed = Input::SHIFT | Input::CTRL | Input::ALT;
    #[cfg(target_os = "macos")]
    let allowed = allowed | Input::COMMAND;
    if modifiers & !allowed != 0 {
        return false;
    }
    let inside = (x as u32) < w && (y as u32) < h;
    match kind {
        Input::LEAVE => !held && code == 0,
        Input::MODIFIERS => focused && code == 0,
        Input::MOVE => code == 0 && (inside || held),
        Input::UP => held && code <= 2,
        Input::DOWN | Input::DOUBLE => inside && code <= 2,
        Input::WHEEL | Input::HORIZONTAL => inside && code != 0,
        Input::CHAR => focused && code >= 32,
        Input::KEY_DOWN | Input::KEY_UP => {
            focused
                && matches!(code,8|9|13|27|32..=40|45..=46|48..=57|65..=90|112..=135|186..=192|219..=222)
        }
        _ => false,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Binding {
    Start,
    Use,
    Wait,
    Restore,
}

/// The desktop can retire a mapping before its placement reaches the worker.
/// Never retry a spent nonce every pump or extend the deadline on another miss.
#[derive(Default)]
pub struct Handoff {
    since: Option<Instant>,
    missing: Option<EditorStream>,
}

impl Handoff {
    pub fn select(
        &mut self,
        now: Instant,
        key: EditorStream,
        size_matches: bool,
        current: Option<(EditorStream, bool)>,
    ) -> Binding {
        if current == Some((key, true)) {
            self.missing(key);
        }
        // A replacement already connected within the deadline gets its own
        // first-frame check, even if this UI pump was delayed.
        if size_matches && current == Some((key, false)) {
            return Binding::Use;
        }
        if self.since.is_some_and(|t| now.duration_since(t) >= HANDOFF) {
            return Binding::Restore;
        }
        self.since.get_or_insert(now);
        if !size_matches || self.missing == Some(key) {
            Binding::Wait
        } else {
            Binding::Start
        }
    }

    pub fn missing(&mut self, key: EditorStream) {
        self.missing = Some(key);
    }

    pub fn hide(&mut self) {
        self.since = None;
    }

    pub fn ready(&mut self) {
        *self = Self::default();
    }
}
