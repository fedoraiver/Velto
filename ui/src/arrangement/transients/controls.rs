use super::*;

impl Transients {
    pub(in crate::arrangement) fn controls(&mut self, ui: &mut Ui, zh: bool) -> Option<Value> {
        let editing = self.preview.is_some();
        let review = self.preview.as_mut().or(self.accepted.as_mut())?;
        let mut accept = false;
        let mut close = false;
        let mut seek = None;
        let id = ("transients", review.query.clip_uid.clone(), editing);
        ui.push_id(id, |ui| {
            ui.horizontal_wrapped(|ui| {
                let title = if editing {
                    "Onset preview"
                } else {
                    "Accepted positions"
                };
                let header = ui.strong(tr(zh, title));
                if let Some(page) = &review.prefix {
                    if page.reverse_automation_ignored {
                        ui.colored_label(
                            ui.visuals().warn_fg_color,
                            tr(zh, "Markers and seeks use the static clip direction. Reverse automation is ignored."),
                        );
                    }
                    header.on_hover_text(format!(
                        "{} · {} Hz · {} ch\n{} [{}, {})\nr{} · v{} · {}",
                        page.clip_uid,
                        page.sample_rate,
                        page.channels,
                        tr(zh, "Source frame interval"),
                        page.source_start_frame,
                        page.source_end_frame,
                        page.revision,
                        page.media_generation,
                        page.fingerprint,
                    ));
                }
                if editing && !matches!(review.state, State::Failed(_)) {
                    ui.spacing_mut().slider_width = 96.;
                    let slider = Slider::new(&mut review.threshold, TransientQuery::MIN_DBFS..=0.)
                        .step_by(1.)
                        .suffix(" dBFS")
                        .text(tr(zh, "Onset threshold"));
                    if ui.add(slider).changed() {
                        review.first = 0;
                    }
                }
                match review.state {
                    State::Failed(message) => {
                        ui.label(tr(zh, message));
                    }
                    State::Ready | State::Pending(_) => {
                        let progress = review.prefix.as_ref().map_or(0, |p| {
                            p.end_offset_frames * 100 / (p.source_end_frame - p.source_start_frame)
                        });
                        ui.label(format!("{} {progress}%", tr(zh, "Detecting onsets")));
                    }
                    State::Complete => {
                        let count = review.candidates();
                        ui.label(format!("{} {count}", tr(zh, "Slice candidates")));
                        if editing {
                            accept = ui
                                .add_enabled(count > 0, Button::new(tr(zh, "Accept positions")))
                                .on_hover_text(tr(
                                    zh,
                                    "Keep local markers without splitting the clip.",
                                ))
                                .clicked();
                        }
                    }
                }
                let label = if editing { "Cancel" } else { "Clear" };
                close = ui.button(tr(zh, label)).clicked();
            });
            if review.state == State::Complete && !close && !accept {
                seek = review.positions(ui, editing, zh);
            }
        });
        if close {
            if editing {
                self.preview = None;
            } else {
                self.accepted = None;
            }
        } else if accept {
            self.accept();
        }
        seek
    }

    pub(in crate::arrangement) fn draw(
        &self,
        timeline: &Timeline,
        painter: &Painter,
        inner: Rect,
        clip: &Clip,
        theme: &Theme,
    ) {
        let Some(review) = self.preview.as_ref().or(self.accepted.as_ref()) else {
            return;
        };
        let visible = painter.clip_rect();
        if clip.uid != review.query.clip_uid || !visible.is_positive() {
            return;
        }
        // Use the same inset edges and cropped beat window as Waveforms::preview.
        let start = if visible.left() == inner.left() {
            review.start
        } else {
            timeline.beat(visible.left()).max(review.start)
        };
        let end = if visible.right() == inner.right() {
            review.end
        } else {
            timeline.beat(visible.right()).min(review.end)
        };
        if start >= end {
            return;
        }
        let points = review.markers();
        let first = points.partition_point(|m| m.beat < start);
        let preview = self.preview.is_some();
        let color = if preview {
            theme.warning
        } else {
            theme.success
        };
        // Dense, zoomed-out clips still expose every exact time in the list.
        let mut last_line = f32::NEG_INFINITY;
        let mut last_dot = f32::NEG_INFINITY;
        for m in points[first..].iter().take_while(|m| m.beat < end) {
            if m.peak_dbfs < review.threshold {
                continue;
            }
            let fraction = ((m.beat - start) / (end - start)) as f32;
            let x = visible.left() + fraction * visible.width();
            let top = pos2(x, inner.top() + 2.);
            if review.included(m) {
                if x - last_line < 3. {
                    continue;
                }
                last_line = x;
                painter.vline(x, inner.y_range(), (if preview { 1. } else { 2. }, color));
                painter.circle_filled(top, 2.5, color);
            } else if x - last_dot.max(last_line) >= 3. {
                last_dot = x;
                painter.circle_stroke(top, 2., (1., theme.muted));
            }
        }
    }
}

impl Review {
    fn positions(&mut self, ui: &mut Ui, editing: bool, zh: bool) -> Option<Value> {
        let count = self
            .markers()
            .iter()
            .filter(|m| m.peak_dbfs >= self.threshold)
            .count();
        if count == 0 {
            ui.label(tr(zh, "No onsets above this threshold."));
            return None;
        }
        let size = (((ui.available_width() - 108.) / 86.) as usize).clamp(1, 24);
        let mut click = None;
        ui.horizontal_wrapped(|ui| {
            if count > size || self.first > 0 {
                if ui
                    .add_enabled(self.first > 0, Button::new("‹"))
                    .on_hover_text(tr(zh, "Previous"))
                    .clicked()
                {
                    self.first = self.first.saturating_sub(size);
                }
                if ui
                    .add_enabled(self.first + size < count, Button::new("›"))
                    .on_hover_text(tr(zh, "Next"))
                    .clicked()
                {
                    self.first += size;
                }
                ui.small(format!("{}/{}", self.first + 1, count));
            }
            for m in self
                .markers()
                .iter()
                .filter(|m| m.peak_dbfs >= self.threshold)
                .skip(self.first)
                .take(size)
            {
                let tip = if !m.slice_candidate {
                    "Clip boundary. No split possible."
                } else if editing {
                    "Click to exclude or restore this position."
                } else {
                    "Click to move the playhead here."
                };
                let label = format!("{:.3} s", m.local_seconds);
                let hint = format!(
                    "{} {:.6} · {} {} · {:.1} dBFS\n{}",
                    tr(zh, "Beat"),
                    m.beat,
                    tr(zh, "Source frame"),
                    m.source_frame,
                    m.peak_dbfs,
                    tr(zh, tip),
                );
                let selected = self.included(m);
                if ui
                    .push_id(m.source_frame, |ui| ui.selectable_label(selected, label))
                    .inner
                    .on_hover_text(hint)
                    .clicked()
                    && m.slice_candidate
                {
                    click = Some((m.source_frame, m.beat));
                }
            }
        });
        let (frame, beat) = click?;
        if editing {
            if !self.excluded.remove(&frame) {
                self.excluded.insert(frame);
            }
            None
        } else {
            Some(json!({"op":"seek","beat":beat}))
        }
    }
}
