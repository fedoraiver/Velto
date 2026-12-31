//! Window-local feedback. Only the message history has interactive controls.
use crate::{Document, Studio, theme, tr};
use egui::*;
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    time::{Duration, Instant},
};
use velto_protocol::{ExportState, Status};

mod history;
#[cfg(test)]
mod tests;

const HISTORY: usize = 20;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Origin {
    viewport: ViewportId,
    pointer: Option<Pos2>,
}

impl Origin {
    pub fn capture(ctx: &Context) -> Self {
        Self {
            viewport: ctx.viewport_id(),
            pointer: ctx.input(|i| i.pointer.hover_pos()),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Diagnostic {
    Project,
    Keyboard,
    Settings,
    Input,
    Recording,
    Backup,
    Audio,
}

#[derive(Clone)]
struct Message {
    text: String,
    warning: bool,
}

struct Bubble {
    message: Message,
    expires: Instant,
}

#[derive(Default)]
pub(super) struct Notifications {
    pub command_origin: Origin,
    file: String,
    current: BTreeMap<Diagnostic, String>,
    last_export: Option<(String, Option<String>, usize)>,
    empty_history: Option<u64>,
    history: VecDeque<Message>,
    open: bool,
    // While bubbles are off, count this batch's history entries for diagnostic
    // deduplication without queuing copies for a later frame.
    muted_posts: Option<usize>,
    pending: Vec<(Option<Origin>, Message)>,
    visible: HashMap<ViewportId, Bubble>,
}

impl Studio {
    pub(super) fn observe_messages(&mut self, doc: &Document) {
        use Diagnostic::*;
        let messages = &mut self.notifications;
        if messages.file != doc.file {
            messages.current.remove(&Project);
            messages.file.clone_from(&doc.file);
        }
        for (source, error) in [
            (Project, doc.error.as_ref()),
            (Keyboard, self.extensions.keyboard.error()),
            (Settings, self.settings.error.as_ref()),
            (Input, self.state.devices.input_error.as_ref()),
            (Recording, self.state.devices.recording_error.as_ref()),
            (Backup, self.settings.backup_error.as_ref()),
            (Audio, self.state.audio_error.as_ref()),
        ] {
            messages.diagnostic(source, error);
        }
        messages.export(&self.state, self.settings.zh);
    }
}

impl Notifications {
    pub fn post(&mut self, text: &str, warning: bool, origin: Option<Origin>) {
        if text.is_empty() {
            return;
        }
        let message = Message {
            text: text.to_owned(),
            warning,
        };
        if let Some(count) = &mut self.muted_posts {
            *count += 1;
        } else {
            self.pending.push((origin, message.clone()));
        }
        self.history.push_front(message);
        self.history.truncate(HISTORY);
    }

    fn diagnostic(&mut self, source: Diagnostic, error: Option<&String>) {
        if self.current.get(&source) == error {
            return;
        }
        if let Some(text) = error {
            self.current.insert(source, text.clone());
            // A failed settings write can also arrive as a command error in this batch.
            let reported = match self.muted_posts {
                Some(count) => self.history.iter().take(count).any(|m| m.text == *text),
                None => self.pending.iter().any(|(_, m)| m.text == *text),
            };
            if !reported {
                self.post(text, true, None);
            }
        } else {
            self.current.remove(&source);
        }
    }

    fn export(&mut self, state: &Status, zh: bool) {
        let Some(status) = state
            .export
            .as_ref()
            .filter(|s| s.done || s.error.is_some())
        else {
            self.last_export = None;
            return;
        };
        let failed = state
            .exports
            .iter()
            .filter(|j| j.state == ExportState::Failed)
            .count();
        if self
            .last_export
            .as_ref()
            .is_some_and(|(path, error, count)| {
                *path == status.path && *error == status.error && *count == failed
            })
        {
            return;
        }
        self.last_export = Some((status.path.clone(), status.error.clone(), failed));
        if failed > 0 && state.exports.len() > 1 {
            self.post(
                &format!(
                    "{}  ·  {}  {failed}",
                    tr(zh, "Export queue"),
                    tr(zh, "Failed")
                ),
                true,
                None,
            );
        } else if let Some(error) = &status.error {
            self.post(error, true, None);
        } else {
            self.post(
                &format!(
                    "{}  ·  {}",
                    tr(zh, "Exported"),
                    crate::widgets::UiPath::new(&status.path)
                ),
                false,
                None,
            );
        }
    }

    pub(crate) fn close(&mut self) {
        self.open = false;
    }

    pub fn history(&mut self, ui: &mut Ui, t: &theme::Theme, zh: bool) {
        let title = tr(zh, "Messages");
        let mut label = RichText::new(&title);
        if !self.current.is_empty() {
            label = label.color(t.warning);
        }
        if ui.small_button(label).clicked() {
            self.open = !self.open;
        }
        crate::floating::Target::Messages.show(
            ui.ctx(),
            Window::new(title)
                .id(Id::new("notification-history"))
                .default_width(420.)
                .vscroll(true),
            Frame::window(&ui.ctx().global_style()),
            &mut self.open,
            |ui| {
                if !self.current.is_empty() {
                    ui.strong(tr(zh, "Current diagnostics"));
                    for text in self.current.values() {
                        ui.colored_label(t.warning, text);
                    }
                    ui.separator();
                }
                ui.strong(tr(zh, "Recent messages"));
                if self.history.is_empty() {
                    ui.weak(tr(zh, "No recent messages"));
                }
                for message in &self.history {
                    let color = if message.warning { t.warning } else { t.text };
                    ui.colored_label(color, &message.text);
                }
            },
        );
    }

    // Immediate children run first. The root collects unclaimed events, including
    // replies to a window that has since been docked or closed.
    fn advance(&mut self, here: Origin, focused: bool, now: Instant, duration: Duration) {
        if duration.is_zero() {
            self.muted_posts = Some(0);
            self.pending.clear();
            self.visible.clear();
            return;
        }
        self.muted_posts = None;
        let root = here.viewport == ViewportId::ROOT;
        self.visible.retain(|_, b| b.expires > now);
        let mut next: Option<Bubble> = None;
        self.pending.retain(|(origin, message)| {
            if !root && !origin.map_or(focused, |o| o.viewport == here.viewport) {
                return true;
            }
            if let Some(bubble) = &mut next {
                bubble.message.text.push('\n');
                bubble.message.text.push_str(&message.text);
                bubble.message.warning |= message.warning;
            } else {
                next = Some(Bubble {
                    message: message.clone(),
                    expires: now + duration,
                });
            }
            false
        });
        if let Some(bubble) = next {
            self.visible.insert(here.viewport, bubble);
        }
    }

    pub fn paint(&mut self, ctx: &Context, here: Origin, t: &theme::Theme, seconds: f32, gap: f32) {
        let now = Instant::now();
        self.advance(
            here,
            ctx.input(|i| i.focused),
            now,
            Duration::from_secs_f32(seconds),
        );
        let Some(bubble) = self.visible.get(&here.viewport) else {
            return;
        };
        ctx.request_repaint_after(bubble.expires - now);
        let bounds = ctx.content_rect().shrink(5.);
        if bounds.width() < 40. || bounds.height() < 24. {
            return;
        }
        let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("notification")));
        let font = t.font_id(theme::TextRole::Body);
        let pad = vec2(10., 6.);
        // A delayed reply belongs to the originating viewport. Its old pointer
        // position must not pin the bubble or extend its lifetime.
        let pointer = here.pointer.filter(|p| ctx.content_rect().contains(*p));
        let area = available(bounds, pointer, gap, font.size * 3. + 2. * pad.y);
        if area.width() <= pad.x * 2. || area.height() <= pad.y * 2. {
            return;
        }
        let width = (area.width() - pad.x * 2.).clamp(1., 360.);
        let rows = ((area.height() - pad.y * 2.) / (font.size * 1.25)).floor();
        let mut job = text::LayoutJob::simple(bubble.message.text.clone(), font, t.text, width);
        job.wrap.max_rows = rows.clamp(1., 5.) as usize;
        let galley = painter.layout_job(job);
        let rect = position(area, pointer, galley.size() + pad * 2.);
        let accent = if bubble.message.warning {
            t.warning
        } else {
            t.success
        };
        painter.rect(
            rect,
            t.radius,
            t.raised,
            Stroke::new(1., accent),
            StrokeKind::Inside,
        );
        painter
            .with_clip_rect(rect)
            .galley(rect.min + pad, galley, t.text);
    }
}

// Prefer wrapping above or below the pointer. Short windows (e.g. Transport)
// can instead use the wider side without covering the cursor's hotspot.
fn available(mut bounds: Rect, pointer: Option<Pos2>, gap: f32, height: f32) -> Rect {
    if let Some(point) = pointer {
        let point = point.max(bounds.min).min(bounds.max);
        let below = bounds.bottom() - point.y - gap;
        let above = point.y - bounds.top() - gap;
        if below >= height || (below >= above && below >= 30.) {
            bounds.min.y = point.y + gap;
        } else if above >= 30. {
            bounds.max.y = point.y - gap;
        } else if point.x <= bounds.center().x {
            bounds.min.x = (point.x + gap).min(bounds.right());
        } else {
            bounds.max.x = (point.x - gap).max(bounds.left());
        }
    }
    bounds
}

fn position(area: Rect, pointer: Option<Pos2>, size: Vec2) -> Rect {
    let size = size.min(area.size());
    let max = area.max - size;
    let pos = match pointer {
        Some(p) => {
            let x = if p.x + size.x <= area.right() {
                p.x
            } else {
                p.x - size.x
            };
            pos2(x, p.y).max(area.min).min(max)
        }
        None => pos2(area.center().x - size.x * 0.5, area.top()),
    };
    Rect::from_min_size(pos, size)
}
