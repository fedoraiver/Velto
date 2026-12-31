//! A plain click on a reference belongs to the empty cell unless the next
//! click opens that same occurrence. Keep the factory and user bindings intact.
use super::*;
use std::time::Duration;

pub(super) struct Click {
    surface: Id,
    source: Id,
    pos: Pos2,
    frame: u64,
    until: f64,
    single: Option<(Gesture, Dispatch)>,
}

#[derive(Default)]
pub(in crate::arrangement::piano) struct Pointer {
    pub quiet: bool,
    pub start_draw: bool,
    pub dispatch: Option<Dispatch>,
    pub select: Option<Value>,
}

impl Mark {
    fn source(self, project: &Project) -> Id {
        let track = &project.tracks[self.track];
        let clip = &track.clips[self.clip];
        Id::new((&track.id, &clip.uid, &clip.notes[self.note].id))
    }
}

impl GhostNotes {
    pub(in crate::arrangement::piano) fn pointer(
        &mut self,
        t: &mut Timeline,
        doc: &Document,
        clip: &Clip,
        tool: Tool,
        editable: bool,
    ) -> Pointer {
        let mut outcome = Pointer::default();
        if self.marks.is_empty() {
            self.click = None;
            return outcome;
        }
        if let Some(g) = t.gesture.filter(|g| g.drag) {
            // The press was silent until this became an ordinary draw drag.
            self.click = None;
            outcome.start_draw = editable
                && tool == Tool::Draw
                && g.modifiers == Modifiers::NONE
                && t.response.drag_started_by(PointerButton::Primary)
                && self.contains(g.origin)
                && matches!(hit(t, clip, g.origin), Target::Space);
            return outcome;
        }
        let released = t.response.clicked_by(PointerButton::Primary);
        if self.click.is_none() && t.press.is_none() && !released {
            return outcome;
        }
        let ctx = &t.timeline.response.ctx;
        if !editable
            || !t.response.enabled()
            || ctx.text_edit_focused()
            || Popup::is_any_open(ctx)
            || ctx.input(|i| {
                timeline::gesture_cancelled(i)
                    || i.modifiers != Modifiers::NONE
                    || i.pointer.secondary_down()
                    || i.pointer.middle_down()
                    || i.events.iter().any(|e| {
                        matches!(
                            e,
                            Event::Key { pressed: true, .. }
                                | Event::MouseWheel { .. }
                                | Event::Zoom(_)
                        )
                    })
            })
        {
            self.click = None;
            return outcome;
        }
        let Some(project) = &doc.project else {
            return outcome;
        };
        let frame = ctx.cumulative_frame_nr();
        let now = ctx.input(|i| i.time);
        let surface = t.response.id.with((
            ctx.viewport_id(),
            doc.revision,
            pending::key(doc, clip),
            &t.pitches.track.id,
            tool as u8,
            t.snap.mode as u8,
            t.snap.step.to_bits(),
            t.x(0.).to_bits(),
            t.scale.to_bits(),
            t.y(0).to_bits(),
            t.row.to_bits(),
        ));
        let prior = self
            .click
            .take()
            .filter(|c| c.surface == surface && frame <= c.frame + 1);
        let origin = t.press.or_else(|| t.gesture.map(|g| g.origin)).or_else(|| {
            // The shared editor excludes margins from gestures. Navigation
            // there is still possible, but there is no single edit to replay.
            t.response
                .interact_pointer_pos()
                .filter(|&p| released && !t.content().contains(p))
        });
        if let Some(pos) = origin {
            let Some(mark) = self
                .at(pos)
                .filter(|_| matches!(hit(t, clip, pos), Target::Space | Target::None))
            else {
                return outcome;
            };
            outcome.quiet = true;
            if released {
                let gesture = t.timeline.gesture.take();
                let source = mark.source(project);
                if prior.is_some_and(|c| {
                    c.source == source
                        && now < c.until
                        && c.pos.distance(pos) <= ctx.options(|o| o.input_options.max_click_dist)
                }) {
                    let track = &project.tracks[mark.track];
                    let placement = &track.clips[mark.clip];
                    outcome.select =
                        Some(json!({"op":"select","track":track.id,"clip":placement.id}));
                    return outcome;
                }
                let single = gesture.and_then(|g| {
                    let dispatch = mouse::route(
                        &t.response,
                        mouse::Target::EmptyRoll,
                        (&clip.uid, source),
                        mouse_at(t, t.pitches.track, clip, pos, Target::Space),
                        false,
                    );
                    (dispatch != Dispatch::Consumed).then_some((g, dispatch))
                });
                let delay = ctx.options(|o| o.input_options.max_double_click_delay);
                self.click = Some(Click {
                    surface,
                    source,
                    pos,
                    frame,
                    until: now + delay,
                    single,
                });
                ctx.request_repaint_after(Duration::from_secs_f64(delay));
                return outcome;
            }
        }
        if let Some(mut click) = prior {
            if now < click.until {
                click.frame = frame;
                ctx.request_repaint_after(Duration::from_secs_f64(click.until - now));
                self.click = Some(click);
            } else if let Some((gesture, dispatch)) = click.single
                && !ctx.input(|i| i.pointer.any_down() || i.pointer.any_released())
                && matches!(hit(t, clip, click.pos), Target::Space)
                && self
                    .at(click.pos)
                    .is_some_and(|mark| mark.source(project) == click.source)
            {
                t.timeline.gesture = Some(gesture);
                outcome.dispatch = Some(dispatch);
            }
        }
        outcome
    }
}
