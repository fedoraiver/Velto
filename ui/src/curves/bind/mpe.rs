//! Pick the actual occurrence, even for unisons and repeated patterns. Create
//! its private source and binding together, never an intermediate channel lane.
use super::*;
use velto_protocol::{Clip, Note};

impl Editor {
    fn open_axis(
        &mut self,
        doc: &Document,
        clip: &Clip,
        note: &Note,
        axis: NoteAxis,
        target: &str,
    ) -> Option<Value> {
        let project = doc.project.as_ref()?;
        let curves = &project.curves;
        self.multi = false;
        if let Some(existing) = curves
            .instances
            .iter()
            .find(|i| i.target == target && i.note_id.as_ref() == Some(&note.id))
        {
            if !self.lanes.contains(&existing.id) {
                self.lanes.push(existing.id.clone());
            }
            self.focus_lane(&existing.id);
            return None;
        }

        let domain = project.curve_target(target).ok()?.domain();
        let transform = CurveTransform {
            id: unused(curves, "map"),
            from: domain.min,
            to: domain.max,
        };
        let neutral = transform.normalized(f64::from(axis.neutral()))?;
        let source = CurveSource {
            id: unused(curves, &format!("shape_{}_", doc.revision)),
            length: note.length,
            points: vec![edit::point("first".into(), 0., neutral)],
        };
        let id = unused(curves, "lane");
        let instance = CurveInstance {
            id: id.clone(),
            source: source.id.clone(),
            note_id: Some(note.id.clone()),
            start: clip.start + note.start,
            length: note.length,
            target: target.into(),
            transform,
            chain: Vec::new(),
            link: None,
        };
        let changes = vec![
            CurveChange::AddSource { source },
            CurveChange::AddInstance { instance },
        ];
        let request = self.request(doc, doc.revision, changes)?;
        self.pending_lane = Some((doc.revision, id));
        Some(request)
    }

    pub(super) fn mpe_menu(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        status: &Status,
        zh: bool,
    ) -> Option<Value> {
        let project = doc.project.as_ref()?;
        let mut request = None;
        ui.menu_button(tr(zh, "Note expression (MPE)"), |ui| {
            let selection = project
                .tracks
                .iter()
                .find(|track| Some(&track.id) == status.track.as_ref())
                .and_then(|track| {
                    track
                        .clips
                        .iter()
                        .find(|clip| {
                            Some(&clip.id) == status.clip.as_ref()
                                && clip.media.is_none()
                                && !clip.notes.is_empty()
                        })
                        .map(|clip| (track, clip))
                });
            let Some((track, clip)) = selection else {
                ui.label(tr(zh, "Select a MIDI clip first."));
                return;
            };
            let axes = NoteAxis::ALL.map(|axis| {
                let name = match axis {
                    NoteAxis::Bend => "Pitch bend",
                    NoteAxis::Pressure => "Note pressure",
                    NoteAxis::Slide => "Slide (CC 74)",
                };
                (axis, axis.address(project, track), tr(zh, name))
            });
            ui.strong(format!("{} · {}", track.name, clip.id));
            let height = ui.spacing().interact_size.y;
            ScrollArea::vertical()
                .id_salt(&clip.uid)
                .max_height(270.)
                .show_rows(ui, height, clip.notes.len(), |ui, rows| {
                    for row in rows {
                        let note = &clip.notes[row];
                        ui.push_id((doc.revision, &note.id), |ui| {
                            ui.horizontal(|ui| {
                                for (axis, target, label) in &axes {
                                    let existing = project.curves.instances.iter().any(|i| {
                                        i.target == *target && i.note_id.as_ref() == Some(&note.id)
                                    });
                                    let text = if existing {
                                        label.clone()
                                    } else {
                                        format!("+ {label}")
                                    };
                                    if ui.selectable_label(existing, text).clicked() {
                                        request = self.open_axis(doc, clip, note, *axis, target);
                                        ui.close();
                                    }
                                }
                                ui.label(format!(
                                    "MIDI {} · {:.4} · {}",
                                    note.midi,
                                    clip.start + note.start,
                                    note.id
                                ));
                            });
                        });
                    }
                });
        });
        request
    }
}
