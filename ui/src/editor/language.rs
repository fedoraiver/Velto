use super::{Draft, Theme, tr};
use egui::{
    text::{CCursor, CCursorRange, LayoutJob, TextFormat},
    *,
};
use serde_json::{Value, json};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use velto_protocol::source::{self, Diagnostic, Method, Token};

const SETTLE: Duration = Duration::from_millis(350);

#[derive(Default)]
pub(super) struct Service {
    version: u64,
    changed_at: Option<Instant>,
    sent: Option<u64>,
    checked: Option<u64>,
    diagnostic: Option<Diagnostic>,
    unavailable: bool,
    editor: Option<Id>,
    cache: String,
    tokens: Vec<Token>,
}

impl Draft {
    // One outstanding request. Edits made while waiting coalesce into the
    // latest snapshot and never enter the Actions result or project history.
    pub(crate) fn language_request(&mut self) -> Option<(u64, Value)> {
        let service = &mut self.language;
        if !self.raw
            || service.editor.is_none()
            || self.text.len() > source::LIVE_BYTES
            || service.sent.is_some()
            || service.checked == Some(service.version)
            || service.changed_at.is_some_and(|t| t.elapsed() < SETTLE)
        {
            return None;
        }
        let method = if service.checked.is_none() {
            Method::Open
        } else {
            Method::Change
        };
        let version = service.version;
        service.sent = Some(version);
        Some((
            version,
            json!({"op":"source_language","method":method,"source":self.text,"version":version}),
        ))
    }

    pub(crate) fn language_retry(&mut self) {
        let service = &mut self.language;
        service.sent = None;
        service.checked = None;
        service.changed_at = Some(Instant::now());
    }

    pub(crate) fn language_reply(&mut self, version: u64, reply: Value) {
        let service = &mut self.language;
        if service.sent != Some(version) {
            return;
        }
        service.sent = None;
        if version != service.version {
            return;
        }
        service.checked = Some(version);
        let result = &reply["result"];
        service.diagnostic = None;
        service.unavailable = true;
        if reply["ok"] != true || result["version"].as_u64() != Some(version) {
            return;
        }
        let Some(diagnostics) = result["diagnostics"].as_array() else {
            return;
        };
        if let Some(first) = diagnostics.first() {
            let Ok(d) = serde_json::from_value::<Diagnostic>(first.clone()) else {
                return;
            };
            if self.text.get(d.start..d.end).is_none() {
                return;
            }
            service.diagnostic = Some(d);
        }
        service.unavailable = false;
    }
}

impl Service {
    pub(super) fn changed(&mut self) {
        self.version = self.version.wrapping_add(1);
        self.changed_at = Some(Instant::now());
        self.diagnostic = None;
        self.unavailable = false;
    }

    pub(super) fn status(
        &self,
        ui: &mut Ui,
        text: &str,
        zh: bool,
        theme: &Theme,
    ) -> Option<CCursorRange> {
        if text.len() > source::LIVE_BYTES {
            ui.weak(tr(
                zh,
                "Live analysis paused for large drafts. Use Validate.",
            ));
        } else if self.unavailable {
            ui.weak(tr(zh, "Live diagnostics unavailable"));
        } else if let Some(d) = &self.diagnostic {
            let message = format!("{} {} · {}", tr(zh, "Line"), d.line, d.message);
            let button =
                Button::new(RichText::new(&message).color(theme.color(crate::theme::State::Error)))
                    .truncate();
            if ui
                .add(button)
                .on_hover_text(format!("{}\n{message}", tr(zh, "Jump to diagnostic")))
                .clicked()
            {
                return Some(CCursorRange::two(
                    CCursor::new(text[..d.start].chars().count()),
                    CCursor::new(text[..d.end].chars().count()),
                ));
            }
        }
        None
    }

    pub(super) fn layout(
        &mut self,
        ui: &Ui,
        text: &str,
        width: f32,
        theme: &Theme,
        font: &FontId,
    ) -> Arc<Galley> {
        let mut job = if text.len() > source::LIVE_BYTES {
            LayoutJob::simple(text.to_owned(), font.clone(), theme.text, width)
        } else {
            let unchanged = self.cache == text;
            if !unchanged {
                self.cache.clear();
                self.cache.push_str(text);
                self.tokens.clear();
                self.tokens.extend(source::tokens(text));
            }
            // TextEdit may lay out new input before it reports changed().
            // Never reuse the previous snapshot's diagnostic on that pass.
            let diagnostic = self.diagnostic.as_ref().filter(|_| unchanged);
            let mut job = highlighted(text, &self.tokens, theme, font, diagnostic);
            job.wrap.max_width = width;
            job
        };
        job.keep_trailing_whitespace = true;
        let height = ui.fonts_mut(|f| f.row_height(font)) + ui.spacing().extra_text_line_spacing;
        for section in &mut job.sections {
            section.format.line_height = Some(height);
        }
        ui.fonts_mut(|f| f.layout_job(job))
    }

    pub(super) fn inspect(&mut self, output: &text_edit::TextEditOutput, text: &str, zh: bool) {
        self.editor = Some(output.response.id);
        if text.len() > source::LIVE_BYTES {
            return;
        }
        output
            .response
            .response
            .clone()
            .on_hover_ui_at_pointer(|ui| {
                let Some(pos) = ui.ctx().pointer_hover_pos() else {
                    return;
                };
                let cursor = output.galley.cursor_from_pos(pos - output.galley_pos);
                let offset = text.byte_index_from_char_index(cursor.index).0;
                if let Some(info) = source::hover(text, offset) {
                    ui.monospace(info.signature);
                    if let Some(line) = info.declaration_line {
                        ui.label(format!("{} {line}", tr(zh, "Declaration line")));
                    }
                }
            });
    }

    pub(super) fn completion_menu(&self, ui: &mut Ui, text: &mut String, zh: bool) -> bool {
        if text.len() > source::LIVE_BYTES {
            return false;
        }
        let mut changed = false;
        ui.menu_button(tr(zh, "Complete"), |ui| {
            let editor = self
                .editor
                .and_then(|id| Some((id, TextEdit::load_state(ui.ctx(), id)?)));
            if let Some((id, mut state)) = editor
                && let Some(cursor) = state.cursor.char_range().filter(|c| c.is_empty())
            {
                let offset = text.byte_index_from_char_index(cursor.primary.index).0;
                let items = source::complete(text, offset);
                if !items.is_empty() {
                    ScrollArea::vertical().max_height(230.).show(ui, |ui| {
                        for item in items {
                            if ui.button(RichText::new(&item.text).monospace()).clicked() {
                                accept(&mut state, text, cursor, item);
                                state.store(ui.ctx(), id);
                                ui.close();
                                ui.ctx().memory_mut(|m| m.request_focus(id));
                                changed = true;
                                break;
                            }
                        }
                    });
                    return;
                }
            }
            ui.weak(tr(zh, "No suggestions at the caret"));
        });
        changed
    }
}

fn accept(
    state: &mut text_edit::TextEditState,
    text: &mut String,
    cursor: CCursorRange,
    item: source::Completion,
) {
    let mut history = state.undoer();
    history.add_undo(&(cursor, text.clone()));
    text.replace_range(item.start..item.end, &item.text);
    let end = text[..item.start + item.text.len()].chars().count();
    let next = CCursorRange::one(CCursor::new(end));
    state.cursor.set_char_range(Some(next));
    let after = (next, text.clone());
    // Feed the edit before committing it so an abandoned redo branch expires.
    history.feed_state(0., &after);
    history.add_undo(&after);
    state.set_undoer(history);
}

fn highlighted(
    text: &str,
    tokens: &[Token],
    theme: &Theme,
    font: &FontId,
    diagnostic: Option<&Diagnostic>,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    let mut offset = 0;
    for token in tokens {
        if offset != token.start {
            job.append(
                &text[offset..token.start],
                0.,
                TextFormat::simple(font.clone(), theme.text),
            );
        }
        let mut format = TextFormat::simple(font.clone(), theme.source_color(token.kind));
        if diagnostic.is_some_and(|d| token.start >= d.start && token.end <= d.end) {
            format.underline = Stroke::new(1., theme.color(crate::theme::State::Error));
        }
        job.append(&text[token.start..token.end], 0., format);
        offset = token.end;
    }
    if offset < text.len() || offset == 0 {
        job.append(
            &text[offset..],
            0.,
            TextFormat::simple(font.clone(), theme.text),
        );
    }
    job
}

pub(crate) fn source_preview(ui: &mut Ui, theme: &Theme) {
    let text = "pattern pulse 1\n    step F#3 \"x... ....\" 96 // pulse\nend";
    let tokens: Vec<_> = source::tokens(text).collect();
    let font = TextStyle::Monospace.resolve(ui.style());
    Frame::new().fill(theme.bg).inner_margin(6.).show(ui, |ui| {
        ui.label(highlighted(text, &tokens, theme, &font, None));
    });
}

#[cfg(test)]
mod tests;
