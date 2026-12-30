//! Drive the file window without opening a package or connecting to the manager.
use crate::{Document, Studio, actions::Action, tr};
use egui::*;
use serde_json::{Value, json};

struct Dialog {
    ctx: Context,
    studio: Studio,
    doc: Document,
    requests: Vec<Value>,
}

#[cfg(windows)]
#[test]
fn ui_path_backup_hover_and_destination_preserve_snapshot_and_request_values() {
    let mut d = Dialog::new(false);
    d.ctx
        .global_style_mut(|style| style.interaction.tooltip_delay = 0.);
    let original = r"\\?\C:\Tour\Saved.veltopack";
    let target = r"\\?\D:\Copies\Restored.veltopack";
    let id = "0123456789abcdef0123456789abcdef";
    d.studio.file_action = Some(Action::RecoverBackup);
    d.studio.file_revision = d.doc.revision;
    d.studio.backups = Some(vec![velto_protocol::BackupInfo {
        file: original.into(),
        project_id: "fixture".into(),
        id: id.into(),
        revision: 4,
        id_persisted: true,
        created_ms: u64::MAX,
    }]);
    let pos = d.labels("Saved.veltopack  ·  0 min ago  ·  #4")[0];
    d.frame(vec![Event::PointerMoved(pos)]);
    d.frame(vec![]);
    let hover = d.frame(vec![]);
    assert!(
        hover
            .shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Text(t)
        if t.galley.text() == r"C:\Tour\Saved.veltopack"))
    );
    d.button(pos, true);
    d.button(pos, false);
    assert_eq!(d.studio.file_id, id);
    d.studio.file_path = target.into();
    let pos = d.labels("Save recovered copy")[0];
    d.button(pos, true);
    d.button(pos, false);
    assert_eq!(
        d.requests,
        [json!({"op":"recover_backup","id":id,"revision":7,"path":target})]
    );
}

impl Dialog {
    fn new(zh: bool) -> Self {
        let ctx = Context::default();
        ctx.global_style_mut(|s| s.animation_time = 0.);
        let (mut doc, _) = crate::arrangement::tests::document();
        doc.file = "Current.veltopack".into();
        doc.revision = 7;
        let mut studio = Studio::default();
        studio.settings.zh = zh;
        studio.doc = Some(Box::new(doc.clone()));
        studio.collection.set_package(json!({"path":doc.file}));
        Self {
            ctx,
            studio,
            doc,
            requests: Vec::new(),
        }
    }

    fn frame(&mut self, events: Vec<Event>) -> FullOutput {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200., 840.))),
            focused: true,
            events,
            ..Default::default()
        };
        let mut out = self.ctx.run_ui(input, |ui| {
            let under = ui.interact(ui.max_rect(), Id::new("under"), Sense::click_and_drag());
            assert!(!under.clicked() && !under.dragged());
            self.requests
                .extend(self.studio.file_dialog(ui.ctx(), &self.doc));
        });
        out.textures_delta.clear();
        assert!(
            !out.viewport_output[&ViewportId::ROOT]
                .commands
                .iter()
                .any(|cmd| matches!(cmd, ViewportCommand::StartDrag | ViewportCommand::Close))
        );
        out
    }

    fn rect(&self) -> Rect {
        self.ctx.memory(|m| m.area_rect(Id::new("files"))).unwrap()
    }

    fn labels(&mut self, key: &str) -> Vec<Pos2> {
        self.frame(vec![]);
        self.frame(vec![]);
        let text = tr(self.studio.settings.zh, key);
        let mut positions: Vec<_> = self
            .frame(vec![])
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == text => {
                    Some(t.pos + t.galley.rect.center().to_vec2())
                }
                _ => None,
            })
            .collect();
        positions.sort_by(|a, b| a.y.total_cmp(&b.y));
        positions
    }

    fn button(&mut self, pos: Pos2, pressed: bool) {
        self.frame(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                pressed,
                button: PointerButton::Primary,
                modifiers: Modifiers::NONE,
            },
        ]);
    }

    fn drag(&mut self, start: Pos2, delta: Vec2) {
        self.button(start, true);
        self.frame(vec![Event::PointerMoved(start + delta)]);
        self.frame(vec![]);
        self.button(start + delta, false);
        self.frame(vec![]);
        assert!(self.requests.is_empty());
    }

    fn move_title(&mut self, key: &str) -> Rect {
        let title = self.labels(key)[0];
        let before = self.rect();
        let delta = vec2(76., 48.);
        self.drag(title, delta);
        let moved = self.rect();
        assert!(moved.min.distance(before.min + delta) <= 1.);
        assert_eq!(moved.size(), before.size());
        assert!(self.labels(key)[0].distance(title + delta) <= 1.);
        moved
    }
}

#[test]
fn open_project_title_drag_preserves_media_grants_and_corner_resize() {
    for zh in [false, true] {
        let mut d = Dialog::new(zh);
        assert!(d.studio.execute(Action::Open, &d.doc, &d.ctx).is_none());
        d.studio.file_path = "Next.veltopack".into();
        let grant = if cfg!(windows) { r"C:\Audio" } else { "/Audio" };
        d.studio.collection.open.directories = grant.into();
        let moved = d.move_title("Open project");
        d.drag(moved.right_bottom() - Vec2::splat(2.), vec2(60., 46.));
        let resized = d.rect();
        assert_eq!(resized.min, moved.min);
        assert!(resized.width() > moved.width() && resized.height() > moved.height());
        assert_eq!(d.studio.file_action, Some(Action::Open));
        assert_eq!(d.studio.file_path, "Next.veltopack");
        assert_eq!(d.studio.collection.open.directories, grant);
        assert!(d.studio.collection.open.pending.is_none());
    }
}

#[test]
fn save_actions_title_drag_requires_separate_preview_and_confirmation_clicks() {
    for (action, confirm) in [
        (Action::SaveAs, "Save and open"),
        (Action::Copy, "Save a copy"),
    ] {
        for stale in [false, true] {
            let mut d = Dialog::new(stale);
            assert!(d.studio.execute(action, &d.doc, &d.ctx).is_none());
            d.studio.file_path = "Next".into();
            d.move_title(action.name());
            assert_eq!(d.studio.file_path, "Next");
            let preview = d.labels("Preview")[0];
            d.button(preview, true);
            assert!(d.requests.is_empty());
            d.button(preview, false);
            let mut command = json!({"op":"pack_project","revision":7,
                "path":"Next.veltopack","media_mode":"copy"});
            assert_eq!(d.requests, [command.clone()]);
            d.studio.collection.sent(&command);
            d.studio.collection_reply(
                "pack_project",
                &json!({"ok":true,"result":{
                    "revision":7,"path":"Next.veltopack","media_mode":"copy","created":false,
                    "preview_id":"reviewed","files":[],"media_bytes":0
                }}),
            );
            d.requests.clear();
            if stale {
                d.doc.revision += 1;
            }
            let pos = d.labels(confirm)[0];
            d.button(pos, true);
            assert!(d.requests.is_empty());
            d.button(pos, false);
            if stale {
                assert!(d.requests.is_empty());
            } else {
                command["preview_id"] = json!("reviewed");
                assert_eq!(d.requests, [command]);
            }
        }
    }
}

#[cfg(windows)]
#[test]
fn ui_path_save_as_shows_friendly_paths_but_previews_the_original_destination() {
    let mut d = Dialog::new(false);
    let current = r"\\?\C:\Tour\Current.veltopack";
    let destination = r"\\?\D:\Copies\New.veltopack";
    d.studio.collection.set_package(json!({"path":current}));
    assert!(d.studio.execute(Action::SaveAs, &d.doc, &d.ctx).is_none());
    d.studio.file_path = destination.into();
    assert!(!d.labels(r"C:\Tour\Current.veltopack").is_empty());
    assert!(!d.labels(r"D:\Copies\New.veltopack").is_empty());
    let pos = d.labels("Preview")[0];
    d.button(pos, true);
    d.button(pos, false);
    assert_eq!(
        d.requests,
        [json!({"op":"pack_project","revision":7,
        "path":destination,"media_mode":"copy"})]
    );
    assert_eq!(d.studio.collection.package["path"], current);
}
