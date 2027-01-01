//! Pointer input through the mixer toolbar, with no engine or native window.
use super::*;

struct Harness {
    ctx: Context,
    doc: Document,
}

impl Harness {
    fn new() -> Self {
        let (mut doc, _) = crate::arrangement::tests::document();
        let project = doc.project.as_mut().unwrap();
        let track = &mut project.tracks[0];
        track.mix_uid = Some("lead".into());
        let a = Strip::capture(track, "lead".into());
        let b = Strip {
            gain_db: -12.,
            pan: 0.5,
            mute: true,
            ..a.clone()
        };
        project.mix_snapshots = [("A", a), ("B", b)]
            .into_iter()
            .map(|(id, strip)| Snapshot {
                id: id.into(),
                name: "Take".into(),
                tracks: vec![strip],
            })
            .collect();
        Self {
            ctx: Context::default(),
            doc,
        }
    }

    fn frame(&self, events: Vec<Event>) -> (FullOutput, Option<Value>) {
        let mut command = None;
        let mut output = self.ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800., 680.))),
                events,
                focused: true,
                ..Default::default()
            },
            |ui| {
                use super::super::{Canvas, Controls, Manager, Mixer, Theme};
                let mixer = Mixer {
                    doc: &self.doc,
                    project: self.doc.project.as_ref().unwrap(),
                    status: &Default::default(),
                    controls: Controls {
                        theme: &Theme::default(),
                        options: Default::default(),
                        sensitivity: 1.,
                        zh: false,
                    },
                    plugins: &Manager::default(),
                    effects_height: 0.,
                };
                command = mixer.toolbar(ui, &mut Canvas::default(), &mut None, |_| {});
            },
        );
        output.textures_delta.clear();
        (output, command)
    }

    fn label(&self, label: &str) -> Pos2 {
        for _ in 0..3 {
            assert_eq!(self.frame(vec![]).1, None);
        }
        self.frame(vec![])
            .0
            .shapes
            .iter()
            .rev()
            .find_map(|clipped| {
                let Shape::Text(text) = &clipped.shape else {
                    return None;
                };
                let center = text.pos + text.galley.rect.center().to_vec2();
                (text.galley.text() == label && clipped.clip_rect.contains(center))
                    .then_some(center)
            })
            .unwrap_or_else(|| panic!("Missing {label}"))
    }

    fn pointer(&self, pos: Pos2, pressed: bool) -> Option<Value> {
        self.frame(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                pressed,
                button: PointerButton::Primary,
                modifiers: Modifiers::NONE,
            },
        ])
        .1
    }

    fn click(&self, label: &str) -> Option<Value> {
        let pos = self.label(label);
        assert_eq!(self.pointer(pos, true), None);
        self.pointer(pos, false)
    }
}

#[test]
fn comparing_same_named_snapshots_only_emits_an_explicit_recall() {
    assert_ne!(tr(true, "Mix snapshots"), "Mix snapshots");
    assert_ne!(tr(true, "Recall mix snapshot"), "Recall mix snapshot");
    let h = Harness::new();
    assert_eq!(h.click("Mix snapshots"), None);
    assert_eq!(h.click("Recall mix"), None);
    assert_eq!(h.click("Take · B"), None);
    h.label("Keys · other    Outside snapshot");
    h.label("Keys · keys    0 → -12 dB · Pan 0 → 0.5 · Mute Off → On");
    assert_eq!(
        h.click("Recall mix"),
        Some(json!({"op":"edit_mix_snapshot","revision":3,"id":"B","action":"recall"}))
    );
    assert_eq!(h.frame(vec![]).1, None);
}

#[test]
fn saving_a_subset_sends_only_ids_and_the_name_at_the_displayed_revision() {
    let mut h = Harness::new();
    h.doc.project.as_mut().unwrap().mix_snapshots.clear();
    assert_eq!(h.click("Mix snapshots"), None);
    assert_eq!(h.click("Save current mix…"), None);
    assert_eq!(h.click("Snapshot name"), None);
    assert_eq!(h.frame(vec![Event::Text("Lead".into())]).1, None);
    assert_eq!(h.click("Keys · other"), None);
    assert_eq!(
        h.click("Save"),
        Some(
            json!({"op":"edit_mix_snapshot","revision":3,"id":"mix1","action":"save",
            "name":"Lead","tracks":["keys"]})
        )
    );
}

#[test]
fn changed_revision_cancels_delete_and_reused_id_blocks_the_whole_recall() {
    let mut h = Harness::new();
    assert_eq!(h.click("Mix snapshots"), None);
    assert_eq!(h.click("Take · B"), None);
    assert_eq!(h.click("Delete"), None);
    let confirm = h.label("Confirm deletion");
    assert_eq!(h.pointer(confirm, true), None);
    h.doc.revision += 1;
    h.doc.project.as_mut().unwrap().tracks[0].mix_uid = Some("replacement".into());
    assert_eq!(h.pointer(confirm, false), None);
    h.label("Keys · keys    Different track identity");
    assert_eq!(h.click("Recall mix"), None);
    assert_eq!(h.click("Delete"), None);
    assert_eq!(
        h.click("Confirm deletion"),
        Some(json!({"op":"edit_mix_snapshot","revision":4,"id":"B","action":"delete"}))
    );
}
