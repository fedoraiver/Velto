//! In-memory egui events. Only the ignored integration test needs a private engine.
use super::*;
use crate::{
    Desktop, Studio,
    layout::{Op, Panel, Side},
};

#[derive(Default)]
struct StudioTest {
    ctx: Context,
    studio: Studio,
    labels: Vec<(String, Pos2)>,
}

#[test]
#[ignore = "python tools/resource_pool_tests.py --gui supplies a private engine"]
fn live_resource_manager() {
    use crate::{Remote, editor::live_tests::wait_for};

    let port = std::env::var("VELTO_RESOURCE_PORT")
        .unwrap()
        .parse()
        .unwrap();
    let remote = Remote::start(port);
    let mut t = StudioTest::default();
    wait_for(&mut t.studio, &remote, |s| s.doc.is_some());
    let doc = t.studio.doc.as_ref().unwrap();
    assert_eq!(doc.file, std::env::var("VELTO_RESOURCE_PROJECT").unwrap());
    let revision = doc.revision;
    t.studio.desktop.workspace.root = None;
    t.studio.desktop.workspace.apply(Op::Show(Panel::Resources));

    // Use the desktop's ticketed request channel and the engine's own catalog.
    let send = |t: &mut StudioTest, request| {
        remote
            .resources(t.studio.resources.ticket, request)
            .unwrap();
        wait_for(&mut t.studio, &remote, |s| s.resources.pending.is_none());
        assert_eq!(t.studio.resources.error, None);
    };
    let list = t.frame(vec![]).unwrap();
    send(&mut t, list);
    for label in [
        "Show Unused",
        "Purge Unused Data…",
        "Force · include history",
    ] {
        let request = t.click(label).unwrap();
        send(&mut t, request);
    }
    assert!(t.click("Confirm purge").is_none());
    assert!(t.has("Affected history · redo:1") && t.has("Candidate · take"));
    assert!(t.click("Cancel").is_none());
    assert!(t.click("Reuse…").is_none());
    let reuse = t.click("Reuse").unwrap();
    assert_eq!(reuse["id"], "media:take");
    send(&mut t, reuse);
    wait_for(&mut t.studio, &remote, |s| {
        s.doc.as_ref().unwrap().revision == revision + 1
    });
    let refresh = t.frame(vec![]).unwrap();
    send(&mut t, refresh);
    let all = t.click("Show Unused").unwrap();
    assert!(t.has("No matching resources"));
    send(&mut t, all);
    assert!(t.click("Find Users").is_none());
    assert!(t.frame(vec![]).is_none());
    assert!(t.has("keys / "));
}

fn item(kind: &str) -> Value {
    json!({"id":format!("{kind}:riff"), "name":"Riff","kind":kind,
        "version":"current","versions":["current"],"size_bytes":4096,
        "users":0,"unused":true,"in_source":false,"protected":false,"references":[]})
}

fn page(row: Value) -> Value {
    json!({"project_id":"demo","revision":42,"resources":[row],"offset":0,"total":1})
}

fn preview(recursive: bool, force: bool) -> Value {
    let mut rows = vec![];
    for (name, reason) in [
        ("Riff", "unused"),
        ("Live", "in_use"),
        ("Locked", "protected"),
        ("Earlier", "history"),
        ("Safe", "backup"),
        ("Shared", "dependency"),
    ] {
        rows.push(json!({
            "id":format!("pattern:{name}"),"name":name,"kind":"pattern","users":if name=="Live"{2}else{0},
            "protected":name=="Locked","in_source":true,"size_bytes":4096,
            "candidate":name=="Riff","reasons":[reason],"dependencies":["block1"],
            "recursive_dependencies":["block2"],"history":["undo:2"],"backups":["backup1"]
        }));
    }
    json!({"project_id":"demo","revision":42,"preview_id":"ticket-7","recursive":recursive,
        "include_history":force,"resources":rows,"candidates":["pattern:Riff"],
        "reclaimable_bytes":17,"affected_history":if force {vec!["undo:2","redo:1"]} else {vec![]}})
}

impl StudioTest {
    fn new() -> Self {
        let mut studio = Studio {
            doc: Some(Box::new(
                serde_json::from_value(json!({
                    "file":"demo.velto","revision":42,"source":"","project":{
                        "id":"demo","id_persisted":true,"title":"Demo","tempo":120.0,
                        "meter":[4,4],"bars":8,"sections":[],"tracks":[{
                            "id":"keys","name":"Keys","color":[80,90,100],"line":1,"sound":"sine",
                            "gain_db":-6.0,"pan":0.0,"mute":false,"solo":false,"clips":[]
                        }]}
                }))
                .unwrap(),
            )),
            ..Default::default()
        };
        studio.state.track = Some("keys".into());
        studio.state.beat = 3.;
        studio.palette.tools = ["list_resources", PREVIEW, PURGE]
            .map(|name| json!({"name":name}))
            .into();
        studio.desktop.workspace.root = None;
        studio.desktop.workspace.apply(Op::Show(Panel::Resources));
        Self {
            ctx: Context::default(),
            studio,
            labels: vec![],
        }
    }

    fn frame(&mut self, events: Vec<Event>) -> Option<Value> {
        let mut output = self.ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280., 820.))),
                focused: true,
                events,
                ..Default::default()
            },
            |ui| {
                assert!(self.studio.draw(ui, 0).is_none());
            },
        );
        output.textures_delta.clear();
        self.labels = output
            .shapes
            .into_iter()
            .filter_map(|shape| {
                if let Shape::Text(t) = shape.shape {
                    Some((
                        t.galley.text().into(),
                        t.pos + t.galley.rect.center().to_vec2(),
                    ))
                } else {
                    None
                }
            })
            .collect();
        self.studio
            .resources
            .take_request()
            .map(|(_, request)| request)
    }

    fn click(&mut self, label: &str) -> Option<Value> {
        for _ in 0..3 {
            assert_eq!(self.frame(vec![]), None);
        }
        let pos = self
            .labels
            .iter()
            .rev()
            .find(|(name, _)| name == label)
            .unwrap_or_else(|| panic!("Missing {label} in {:?}", self.labels))
            .1;
        let button = |pressed| {
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    pressed,
                    button: PointerButton::Primary,
                    modifiers: Modifiers::NONE,
                },
            ]
        };
        let down = self.frame(button(true));
        let up = self.frame(button(false));
        assert!(down.is_none() || up.is_none());
        down.or(up)
    }

    fn reply(&mut self, result: Value) {
        let manager = &mut self.studio.resources;
        manager.receive(manager.ticket, json!({"ok":true,"result":result}));
        assert!(manager.error.is_none(), "{:?}", manager.error);
    }

    fn load(&mut self, row: Value) {
        assert_eq!(
            self.frame(vec![]),
            Some(json!({"op":"list_resources","offset":0,"limit":100}))
        );
        self.reply(page(row));
    }

    fn review(&mut self) {
        self.load(item("pattern"));
        assert_eq!(
            self.click("Purge Unused Data…"),
            Some(Preview::request(42, false, false))
        );
        self.reply(preview(false, false));
    }

    fn has(&self, partial: &str) -> bool {
        self.labels.iter().any(|(label, _)| label.contains(partial))
    }
}

#[test]
fn frozen_pattern_users_select_the_track_for_thaw() {
    let mut t = StudioTest::new();
    let mut row = item("pattern");
    row["references"] = json!([{"instance":"demo:a","track":"keys","clip":"a","frozen":true}]);
    row["users"] = json!(1);
    row["unused"] = json!(false);
    row["in_source"] = json!(true);
    t.load(row);
    assert!(t.click("Find Users").is_none());
    assert_eq!(
        t.click("keys / a"),
        Some(json!({"op":"select","track":"keys"}))
    );
    assert!(t.has("Frozen track"));
}

#[test]
fn find_shared_clip_users_filter_and_protect_without_optimistic_edits() {
    let mut t = StudioTest::new();
    let mut row = item("pattern");
    row["references"] = json!([{"instance":"demo:a","track":"keys","clip":"a","line":8,"start":0.0},
        {"instance":"demo:b","track":"keys","clip":"b","line":12,"start":4.0}]);
    row["users"] = json!(2);
    row["unused"] = json!(false);
    row["in_source"] = json!(true);
    t.load(row);
    assert!(t.click("Find Users").is_none());
    assert_eq!(
        t.click("keys / b"),
        Some(json!({"op":"select","track":"keys","clip":"b"}))
    );
    assert!(t.has("2 · Shared") && t.has("demo:a") && t.has("Line 12"));
    t.reply(json!({"revision":42}));
    assert!(t.click("Back to resources").is_none());
    assert_eq!(
        t.click("Show Unused"),
        Some(json!({"op":"list_resources","offset":0,"limit":100,"filter":{"unused":true}}))
    );
    let mut rows = page(item("pattern"));
    rows["total"] = json!(101);
    rows["resources"] = json!(
        (0..100)
            .map(|i| item(&format!("asset{i}")))
            .collect::<Vec<_>>()
    );
    t.reply(rows);
    assert_eq!(t.click("Next").unwrap()["offset"], 100);
    let mut last = page(item("pattern"));
    last["offset"] = json!(100);
    last["total"] = json!(101);
    t.reply(last);
    assert_eq!(
        t.click("Protected"),
        Some(json!({"op":"protect_resource","revision":42,"id":"pattern:riff","protected":true}))
    );
    assert!(t.has("0 · Unused") && t.has("4096 B"));
    assert!(
        !t.studio.resources.page.as_ref().unwrap().resources[0]
            .resource
            .protected
    );
    t.reply(json!({"revision":43}));
    t.studio.doc.as_mut().unwrap().revision = 43;
    assert_eq!(t.frame(vec![]).unwrap()["filter"], json!({"unused":true}));
    let mut row = page(item("pattern"));
    row["revision"] = json!(43);
    row["resources"][0]["protected"] = json!(true);
    t.reply(row);
    assert_eq!(
        t.click("Protected"),
        Some(json!({"op":"protect_resource","revision":43,"id":"pattern:riff","protected":false}))
    );
}

#[test]
fn recorded_take_and_offline_slots_show_version_specific_users() {
    let mut t = StudioTest::new();
    let mut take = item("media");
    take["recording"] = json!(true);
    take["recording_version"] = json!("current");
    take["media_versions"] = json!([{"version":"current","frames":321,"sample_rate":1000}]);
    take["references"] = json!([{"instance":"keys:a","track":"keys","clip":"a",
        "source_frames":{"start":10,"end":310}}]);
    take["users"] = json!(1);
    take["in_source"] = json!(true);
    t.load(take);
    assert!(t.click("Find Users").is_none());
    assert!(t.frame(vec![]).is_none());
    assert!(t.has("Recorded take") && t.has("321 frames") && t.has("1000 Hz"));
    assert!(t.has("Source frames [10, 310)"));
    let mut t = StudioTest::new();
    let mut preset = item("plugin_state");
    preset["state_version"] = json!(7);
    preset["component_bytes"] = json!(40);
    preset["controller_bytes"] = json!(0);
    preset["references"] = json!([
        {"instance":"fx","placed":true,"track":"keys","slot":"send","position":0,"bypassed":true,"line":15},
        {"instance":"spare","placed":false,"line":16}
    ]);
    preset["users"] = json!(2);
    t.load(preset);
    assert!(t.click("Find Users").is_none());
    assert_eq!(
        t.click("keys / send"),
        Some(json!({"op":"select","track":"keys"}))
    );
    assert!(t.has("Insert position 1") && t.has("Bypassed") && t.has("Unplaced"));
    assert!(t.has("State format 7") && t.has("Controller 0 B"));
}

#[test]
fn reuse_targets_are_explicit_and_do_not_send_paths_or_state_bytes() {
    for kind in ["pattern", "media", "plugin_state", "curve_source"] {
        let mut t = StudioTest::new();
        t.load(item(kind));
        assert!(t.click("Reuse…").is_none());
        let mut expected = json!({"op":"reuse_resource","revision":42,"id":format!("{kind}:riff"),"version":"current"});
        let button = match kind {
            "pattern" => {
                expected["track"] = json!("keys");
                expected["start"] = json!(3.0);
                "Reuse"
            }
            "plugin_state" => {
                assert!(t.click("Reuse").is_none());
                t.studio.resources.selected.instance = "fresh".into();
                expected["instance"] = json!("fresh");
                "Reuse"
            }
            _ => "Restore definition",
        };
        assert_eq!(t.click(button), Some(expected));
    }
}

#[test]
fn recursive_preview_uses_only_engine_savings_and_confirmation_once() {
    let mut t = StudioTest::new();
    t.review();
    assert_eq!(
        t.click("Recursive"),
        Some(Preview::request(42, true, false))
    );
    assert!(t.studio.resources.preview.is_none());
    t.reply(preview(true, false));
    assert!(
        t.click("Skipped · Safe    Pattern    Users 0    4096 B    Backup")
            .is_none()
    );
    assert_eq!(
        t.click("Confirm purge"),
        Some(json!({"op":PURGE,"revision":42,"preview_id":"ticket-7"}))
    );
    for label in [
        "Reclaimable · 17 B",
        "Candidate · Riff",
        "Currently used",
        "Protected",
        "History",
        "Backup",
        "Dependency",
        "Backups · backup1",
        "Recursive dependencies · block2",
    ] {
        assert!(t.has(label), "Missing {label} in {:?}", t.labels);
    }
    assert!(t.frame(vec![]).is_none() && !t.has("Confirm purge"));
    t.reply(
        json!({"project_id":"demo","revision":43,"preview_id":"ticket-7","purged":["pattern:Riff"],
        "reclaimed_bytes":12,"affected_history":[]}),
    );
    t.studio.doc.as_mut().unwrap().revision = 43;
    assert_eq!(t.frame(vec![]).unwrap()["op"], "list_resources");
    let mut empty = page(item("pattern"));
    empty["revision"] = json!(43);
    empty["resources"] = json!([]);
    empty["total"] = json!(0);
    t.reply(empty);
    assert!(t.frame(vec![]).is_none() && t.has("Reclaimed · 12 B"));
}

#[test]
fn force_requires_separate_consent_after_every_preview_and_clears_on_error() {
    let mut t = StudioTest::new();
    t.review();
    assert_eq!(
        t.click("Force · include history"),
        Some(Preview::request(42, false, true))
    );
    let mut forced = preview(false, true);
    forced["confirm_history"] = json!(true);
    t.reply(forced);
    assert!(t.click("Confirm purge").is_none());
    assert!(t.has("Affected history · undo:2, redo:1"));
    let consent = "I accept the loss of the listed undo and redo steps.";
    assert!(t.click(consent).is_none());
    assert_eq!(t.click("Recursive"), Some(Preview::request(42, true, true)));
    t.reply(preview(true, true));
    assert!(t.click("Confirm purge").is_none());
    assert!(t.click(consent).is_none());
    assert_eq!(
        t.click("Confirm purge"),
        Some(json!({"op":PURGE,"revision":42,"preview_id":"ticket-7","confirm_history":true}))
    );
    let manager = &mut t.studio.resources;
    manager.receive(
        manager.ticket,
        json!({"ok":false,"error":"Preview expired"}),
    );
    assert!(t.frame(vec![]).is_none() && !t.has("Confirm purge") && t.has("Preview expired"));
    assert_eq!(
        t.click("Purge Unused Data…"),
        Some(Preview::request(42, false, false))
    );
}

#[test]
fn stale_or_inconsistent_replies_cannot_arm_a_purge() {
    for (key, value) in [
        ("project_id", json!("wrong")),
        ("revision", json!(41)),
        ("preview_id", json!("")),
        ("include_history", json!(true)),
        ("candidates", json!(["pattern:Locked"])),
        ("affected_history", json!(["undo:2"])),
    ] {
        let mut t = StudioTest::new();
        t.load(item("pattern"));
        t.click("Purge Unused Data…").unwrap();
        let mut result = preview(false, false);
        result[key] = value;
        let manager = &mut t.studio.resources;
        manager.receive(manager.ticket, json!({"ok":true,"result":result}));
        assert!(
            manager.error.is_some() && manager.preview.is_none(),
            "{key}"
        );
    }
    for change in ["revision", "project", "file", "invalid", "hidden"] {
        let mut t = StudioTest::new();
        t.review();
        let doc = t.studio.doc.as_mut().unwrap();
        match change {
            "revision" => doc.revision += 1,
            "project" => doc.project.as_mut().unwrap().id = "another".into(),
            "file" => doc.file = "another.velto".into(),
            "invalid" => doc.error = Some("Invalid source".into()),
            _ => t.studio.desktop.workspace.apply(Op::Hide(Panel::Resources)),
        }
        let old = t.studio.resources.ticket;
        let next = t.frame(vec![]);
        assert!(next.is_none_or(|v| v["op"] == "list_resources"));
        t.studio
            .resources
            .receive(old, json!({"ok":true,"result":preview(false,false)}));
        assert!(
            t.studio.resources.preview.is_none() && !t.has("Confirm purge"),
            "{change}"
        );
    }
}

#[test]
fn layout_saves_split_and_pinned_panel_without_review_or_permissions() {
    let mut t = StudioTest::new();
    t.review();
    let d = &mut t.studio.desktop;
    d.workspace
        .apply(Op::Move(Panel::Browser, Some(Panel::Resources), Side::Left));
    d.layouts.insert("split".into(), d.workspace.clone());
    d.workspace.apply(Op::Detach(Panel::Resources));
    d.workspace.windows[0].pinned = true;
    let saved = serde_json::to_value(&*d).unwrap();
    for field in [
        "preview_id",
        "confirm_history",
        "include_history",
        "permissions",
    ] {
        assert!(!saved.to_string().contains(field));
    }
    let mut restored = Desktop::load(saved).unwrap();
    assert!(restored.workspace.windows[0].pinned);
    assert_eq!(restored.workspace.windows[0].panel, Panel::Resources);
    assert!(
        restored
            .layouts
            .get_mut("split")
            .unwrap()
            .active(Panel::Resources)
    );
    assert!(
        restored
            .layouts
            .get_mut("split")
            .unwrap()
            .active(Panel::Browser)
    );
    restored.workspace.apply(Op::Return(Panel::Resources));
    assert!(restored.workspace.active(Panel::Resources) && restored.workspace.windows.is_empty());
}
