//! Only in-memory desktop state and egui input. No window, engine or device.
use super::*;
use crate::{Desktop, actions::Binding, editor::live_tests::click};
use egui::{
    FullOutput, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, ViewportCommand, ViewportId,
    pos2, vec2,
};
use serde_json::json;

fn key(key: Key, pressed: bool, repeat: bool) -> Event {
    Event::Key {
        key,
        physical_key: Some(key),
        pressed,
        repeat,
        modifiers: Modifiers::NONE,
    }
}

pub(crate) fn escape(ctx: &Context, studio: &mut Studio) {
    for events in [
        vec![],
        vec![],
        vec![key(Key::Escape, true, false)],
        vec![key(Key::Escape, false, false)],
    ] {
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1320., 840.))),
                focused: true,
                events,
                ..Default::default()
            },
            |ui| assert!(studio.draw(ui, 0).is_none()),
        );
        output.textures_delta.clear();
    }
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        pressed,
        button: PointerButton::Primary,
        modifiers: Modifiers::NONE,
    }
}

struct DesktopUi {
    ctx: Context,
    studio: Studio,
}

impl DesktopUi {
    fn new() -> Self {
        let (doc, state) = crate::arrangement::tests::document();
        let mut studio = Studio {
            doc: Some(Box::new(doc)),
            state,
            ..Default::default()
        };
        studio.desktop.theme.base.interface_animations = false;
        let ctx = Context::default();
        ctx.global_style_mut(|style| style.animation_time = 0.);
        let mut ui = Self { ctx, studio };
        ui.settle();
        ui
    }

    fn frame_with(
        &mut self,
        events: Vec<Event>,
        mut before: impl FnMut(&mut Studio, &mut Ui),
    ) -> FullOutput {
        let mut out = self.ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1320., 840.))),
                focused: true,
                events,
                ..Default::default()
            },
            |ui| {
                before(&mut self.studio, ui);
                assert!(self.studio.draw(ui, 0).is_none());
            },
        );
        out.textures_delta.clear();
        assert!(
            out.viewport_output[&ViewportId::ROOT]
                .commands
                .iter()
                .all(|cmd| !matches!(cmd, ViewportCommand::Close))
        );
        assert!(
            self.studio
                .desktop
                .workspace
                .valid(&self.studio.desktop.panels)
        );
        out
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.frame_with(events, |_, _| {});
    }

    fn settle(&mut self) {
        for _ in 0..3 {
            self.frame(vec![]);
        }
    }

    fn press(&mut self, k: Key) {
        self.frame(vec![key(k, true, false)]);
        self.frame(vec![key(k, false, false)]);
    }

    fn click_at(&mut self, pos: Pos2) {
        for pressed in [true, false] {
            self.frame(vec![Event::PointerMoved(pos), button(pos, pressed)]);
        }
    }

    fn title_point(&self, layer: LayerId, visible: Rect) -> Pos2 {
        let title = self
            .ctx
            .read_response(layer.id.with("__title_click"))
            .unwrap();
        assert_eq!(title.layer_id, layer);
        let exposed = title.interact_rect.intersect(visible);
        assert!(exposed.is_positive());
        let pos = exposed.center();
        assert_eq!(self.ctx.layer_id_at(pos), Some(layer));
        pos
    }

    fn stack(&self) -> Vec<Target> {
        self.studio
            .detached
            .floating
            .order
            .iter()
            .map(|(_, w)| w.clone())
            .collect()
    }

    fn detach(&mut self, panel: Panel, x: f32) {
        self.studio.desktop.workspace.apply(Op::Detach(panel));
        let w = self.studio.desktop.workspace.windows.last_mut().unwrap();
        w.pos = Some(pos2(x, 475.));
        w.size = vec2(300., 230.);
        self.settle();
    }
}

#[test]
fn close_last_floating_window_uses_click_order_even_across_passes_pin_and_background_focus() {
    let mut ui = DesktopUi::new();
    let a = Target::Detached(Panel::Source);
    ui.detach(Panel::Source, 16.);
    let mut returned = ui.studio.desktop.workspace.clone();
    returned.apply(Op::Return(Panel::Source));
    ui.studio.settings.open = true;
    ui.settle();
    assert!(click(&ui.ctx, &mut ui.studio, 0, "Messages").is_none());
    ui.settle();
    assert_eq!(ui.stack(), [a.clone(), Target::Settings, Target::Messages]);
    let order = &ui.studio.detached.floating.order;
    let (source, settings, messages) = (order[0].0, order[1].0, order[2].0);
    // Automatic placement can put Messages over the exposed end of the Source title.
    let screen = ui.ctx.content_rect();
    let start = ui.title_point(messages, screen);
    let end = screen.center();
    ui.frame(vec![Event::PointerMoved(start), button(start, true)]);
    ui.frame(vec![Event::PointerMoved(end)]);
    ui.frame(vec![button(end, false)]);
    ui.settle();
    assert_eq!(ui.ctx.layer_id_at(end), Some(messages));
    let settings_rect = ui.ctx.memory(|m| m.area_rect(settings.id)).unwrap();
    ui.click_at(ui.title_point(source, screen.with_max_x(settings_rect.left())));
    assert_eq!(ui.studio.focus, Some(Panel::Source));
    assert_eq!(ui.stack(), [Target::Settings, Target::Messages, a.clone()]);
    ui.studio.desktop.workspace.windows[0].pinned = true;
    ui.frame(vec![Event::PointerMoved(ui.title_point(settings, screen))]);
    let tab = ui
        .ctx
        .read_response(Id::new(("workspace-tab", Panel::Inspector)))
        .unwrap();
    assert_eq!(ui.ctx.layer_id_at(tab.rect.center()), Some(tab.layer_id));
    ui.click_at(tab.rect.center());
    ui.settle();
    assert_eq!(ui.studio.focus, Some(Panel::Inspector));
    assert_eq!(ui.stack(), [Target::Settings, Target::Messages, a]);
    ui.studio.draft.dirty = true;
    let mut passes = 0;
    ui.frame_with(vec![key(Key::Escape, true, false)], |_, ui| {
        passes += 1;
        if passes == 1 {
            ui.ctx().request_discard("Exercise a second input pass");
        }
    });
    assert!(passes > 1);
    assert!(ui.studio.draft.dirty);
    assert!(ui.studio.desktop.workspace == returned);
    assert_eq!(ui.stack(), [Target::Settings, Target::Messages]);
    ui.frame(vec![key(Key::Escape, true, true)]);
    ui.frame(vec![key(Key::Escape, false, false)]);
    assert_eq!(ui.stack(), [Target::Settings, Target::Messages]);
    ui.press(Key::Escape);
    assert_eq!(ui.stack(), [Target::Settings]);
    ui.press(Key::Escape);
    assert!(!ui.studio.settings.open);
    ui.press(Key::Escape);
    assert!(ui.stack().is_empty());
    assert!(ui.studio.desktop.workspace == returned);
}

#[test]
fn close_last_floating_window_respects_explicit_panel_focus_restore_and_desktop_ownership() {
    let mut ui = DesktopUi::new();
    let mut other = DesktopUi::new();
    other.studio.settings.open = true;
    other.settle();
    ui.detach(Panel::Source, 12.);
    ui.detach(Panel::Steps, 500.);
    ui.studio.desktop.keys.push(Binding {
        key: "f12".into(),
        command: Action::Source.id().into(),
        priority: 10,
        ..Default::default()
    });
    ui.press(Key::F12);
    assert_eq!(ui.stack().last(), Some(&Target::Detached(Panel::Source)));
    ui.studio.desktop.workspace.windows.reverse();
    ui.settle();
    ui.press(Key::Escape);
    assert_eq!(ui.stack(), [Target::Detached(Panel::Steps)]);
    assert!(other.studio.settings.open);
    ui.studio.desktop.workspace.apply(Op::Return(Panel::Steps));
    ui.studio.detached.restore_layout();
    ui.settle();
    let docked = ui.studio.desktop.workspace.clone();
    ui.press(Key::Escape);
    assert!(ui.stack().is_empty());
    assert!(ui.studio.desktop.workspace == docked);
    other.press(Key::Escape);
    assert!(!other.studio.settings.open);
}

#[test]
fn settings_search_yields_to_popups_and_clears_before_the_window_closes() {
    let mut ui = DesktopUi::new();
    ui.studio
        .desktop
        .keys
        .retain(|b| b.command == Action::CloseLastFloatingWindow.id());
    ui.studio.desktop.keys.push(Binding {
        key: "f".into(),
        command: Action::SearchSettings.id().into(),
        ..Default::default()
    });
    ui.frame(vec![key(Key::F, true, false), Event::Text("f".into())]);
    ui.frame(vec![key(Key::F, false, false)]);
    ui.settle();
    assert!(ui.ctx.egui_wants_keyboard_input());
    assert!(!ui.studio.settings.clear_search());
    ui.frame(vec![Event::Text("notifications".into())]);
    assert!(click(&ui.ctx, &mut ui.studio, 0, "Reset").is_none());
    assert!(Popup::is_any_open(&ui.ctx) || ui.ctx.any_popup_open());
    ui.press(Key::Escape);
    ui.settle();
    assert!(ui.studio.settings.clear_search());
    ui.studio.settings.focus_search();
    ui.settle();
    ui.frame(vec![Event::Paste("buffer".into())]);
    ui.press(Key::Escape);
    assert!(ui.studio.settings.open);
    assert!(!ui.studio.settings.clear_search());
    assert_eq!(ui.stack(), [Target::Settings]);
    ui.press(Key::Escape);
    assert!(!ui.studio.settings.open);
}

#[test]
fn settings_search_clear_keeps_the_window_on_top_across_discarded_passes() {
    let mut ui = DesktopUi::new();
    ui.studio.settings.open = true;
    ui.settle();
    assert!(click(&ui.ctx, &mut ui.studio, 0, "Messages").is_none());
    ui.settle();
    ui.studio.desktop.keys = vec![
        Binding {
            key: "f10 f11".into(),
            command: Action::SearchSettings.id().into(),
            ..Default::default()
        },
        Binding {
            key: "f12".into(),
            command: Action::CloseLastFloatingWindow.id().into(),
            ..Default::default()
        },
    ];
    ui.press(Key::F10);
    assert_eq!(ui.studio.extensions.waiting(), Some("f10"));
    assert_eq!(
        ui.studio.extensions.hints.action(Action::SearchSettings),
        "f10 f11"
    );
    ui.press(Key::F11);
    ui.settle();
    let stack = [Target::Messages, Target::Settings];
    assert_eq!(ui.stack(), stack);
    assert!(ui.ctx.egui_wants_keyboard_input());
    ui.frame(vec![Event::Paste("buffer".into())]);
    ui.press(Key::Escape);
    assert_eq!(ui.stack(), stack);
    ui.settle();
    let mut passes = 0;
    ui.frame_with(vec![key(Key::F12, true, false)], |_, ui| {
        passes += 1;
        if passes == 1 {
            ui.ctx().request_discard("Settings search clear");
        }
    });
    assert!(passes > 1);
    assert_eq!(ui.stack(), stack);
    assert!(ui.studio.settings.open);
    ui.frame(vec![key(Key::F12, true, true)]);
    ui.frame(vec![key(Key::F12, false, false)]);
    assert_eq!(ui.stack(), stack);
    ui.press(Key::F12);
    assert!(!ui.studio.settings.open);
    assert_eq!(ui.stack(), [Target::Messages]);
}

#[test]
fn close_last_floating_window_never_revives_a_cleared_or_shadowed_dialog_key() {
    let mut ui = DesktopUi::new();
    ui.studio.settings.open = true;
    ui.settle();
    ui.studio.file_action = Some(Action::Export);
    ui.studio.desktop.keys.clear();
    ui.studio.desktop = Desktop::load(json!(ui.studio.desktop)).unwrap();
    ui.settle();
    ui.press(Key::Escape);
    assert_eq!(ui.studio.file_action, Some(Action::Export));
    let close = Action::CloseLastFloatingWindow;
    ui.studio.desktop.keys = vec![
        Binding {
            key: "f10 f11".into(),
            command: close.id().into(),
            ..Default::default()
        },
        Binding {
            key: "f10 f11".into(),
            command: Action::Stop.id().into(),
            priority: 5,
            ..Default::default()
        },
    ];
    ui.press(Key::F10);
    ui.press(Key::F11);
    assert!(ui.studio.extensions.hints.action(close).is_empty());
    assert!(ui.studio.file_action.is_some());
    ui.studio.desktop.keys.pop();
    ui.press(Key::F10);
    assert!(ui.studio.extensions.waiting().is_some());
    ui.press(Key::Escape);
    assert!(ui.studio.extensions.waiting().is_none());
    assert_eq!(ui.studio.extensions.hints.action(close), "f10 f11");
    ui.press(Key::F10);
    ui.press(Key::F11);
    assert!(ui.studio.file_action.is_none() && ui.studio.settings.open);
    ui.studio.file_action = Some(Action::New);
    ui.settle();
    ui.press(Key::Escape);
    assert_eq!(ui.studio.file_action, Some(Action::New));
    ui.press(Key::F10);
    ui.press(Key::F11);
    assert_eq!(ui.stack(), [Target::Settings]);
}

#[test]
fn close_last_floating_window_leaves_menu_modal_text_drag_and_layer_cancellation_local() {
    let mut ui = DesktopUi::new();
    ui.detach(Panel::Source, 16.);
    assert!(click(&ui.ctx, &mut ui.studio, 0, "Menu").is_none());
    assert!(Popup::is_any_open(&ui.ctx) || ui.ctx.any_popup_open());
    ui.press(Key::Escape);
    assert_eq!(ui.stack(), [Target::Detached(Panel::Source)]);
    ui.settle();
    let modal = |_: &mut Studio, ui: &mut Ui| {
        egui::Modal::new(Id::new("confirmation")).show(ui.ctx(), |ui| ui.label("Confirm"));
    };
    ui.frame_with(vec![], modal);
    ui.frame_with(vec![key(Key::Escape, true, false)], modal);
    ui.frame(vec![key(Key::Escape, false, false)]);
    ui.settle();
    assert_eq!(ui.stack(), [Target::Detached(Panel::Source)]);
    let mut draft = String::from("unsaved");
    ui.frame_with(vec![], |_, ui| {
        ui.text_edit_singleline(&mut draft).request_focus();
    });
    ui.frame_with(vec![key(Key::Escape, true, false)], |_, ui| {
        ui.text_edit_singleline(&mut draft);
    });
    ui.frame(vec![key(Key::Escape, false, false)]);
    assert_eq!(draft, "unsaved");
    assert_eq!(ui.stack(), [Target::Detached(Panel::Source)]);
    let start = ui.studio.desktop.workspace.windows[0].pos.unwrap() + vec2(110., 15.);
    ui.frame(vec![Event::PointerMoved(start), button(start, true)]);
    let end = start + vec2(40., 60.);
    ui.frame(vec![Event::PointerMoved(end)]);
    ui.press(Key::Escape);
    ui.frame(vec![button(end, false)]);
    ui.settle();
    assert_eq!(ui.stack(), [Target::Detached(Panel::Source)]);
    ui.press(Key::F8);
    ui.press(Key::Escape);
    assert_eq!(ui.stack(), [Target::Detached(Panel::Source)]);
    ui.press(Key::Escape);
    assert!(ui.stack().is_empty());
}

#[test]
fn close_last_floating_window_does_not_reveal_a_shadowed_action_during_drags() {
    let mut ui = DesktopUi::new();
    ui.detach(Panel::Source, 16.);
    ui.studio.desktop.keys = vec![
        Binding {
            key: "f11".into(),
            command: Action::Stop.id().into(),
            ..Default::default()
        },
        Binding {
            key: "f11".into(),
            command: Action::CloseLastFloatingWindow.id().into(),
            priority: 1,
            ..Default::default()
        },
    ];
    ui.frame_with(vec![key(Key::F11, true, false)], |_, ui| {
        DragAndDrop::set_payload(ui.ctx(), 1u32);
    });
    DragAndDrop::clear_payload(&ui.ctx);
    ui.frame(vec![key(Key::F11, false, false)]);
    assert_eq!(ui.stack(), [Target::Detached(Panel::Source)]);
    ui.studio.dock.drag = Some(Panel::Piano);
    ui.press(Key::F11);
    assert_eq!(ui.stack(), [Target::Detached(Panel::Source)]);
    ui.studio.dock.drag = None;
    ui.settle();
    ui.press(Key::F11);
    assert!(ui.stack().is_empty());
}

#[test]
fn close_last_floating_window_reactivates_a_tool_above_the_panel_editor() {
    let mut ui = DesktopUi::new();
    ui.studio.tap.open();
    ui.settle();
    ui.studio.panel_editor.open = true;
    ui.settle();
    assert_eq!(ui.stack(), [Target::TapTempo, Target::Panels]);
    ui.studio.tap.open();
    ui.settle();
    assert_eq!(ui.stack(), [Target::Panels, Target::TapTempo]);
    ui.press(Key::Escape);
    assert_eq!(ui.stack(), [Target::Panels]);
    ui.press(Key::Escape);
    assert!(!ui.studio.panel_editor.open);
    assert!(ui.stack().is_empty());
}

#[test]
fn close_last_floating_window_protects_a_time_map_draft_without_skipping_it() {
    let mut ui = DesktopUi::new();
    ui.detach(Panel::Source, 16.);
    let doc = ui.studio.doc.as_ref().unwrap();
    let revision = doc.revision;
    ui.studio.time_map = Some(crate::time_map::Editor::new(
        revision,
        doc.project.as_ref().unwrap(),
    ));
    assert!(click(&ui.ctx, &mut ui.studio, 0, "+ Tempo point").is_none());
    ui.settle();
    ui.press(Key::Escape);
    assert_eq!(
        ui.stack(),
        [Target::Detached(Panel::Source), Target::TimeMap]
    );
    assert_eq!(ui.studio.doc.as_ref().unwrap().revision, revision);
    assert!(ui.studio.time_map.is_some());
}

#[test]
fn close_last_floating_window_requires_a_current_focused_workspace_event() {
    let mut ui = DesktopUi::new();
    ui.studio.settings.open = true;
    ui.settle();
    let view = ui
        .studio
        .views
        .iter()
        .find(|v| v["windowFocus"] == true)
        .unwrap();
    let command = json!({"id":Action::CloseLastFloatingWindow.id(), "arguments":{},
        "revision":view["revision"],"panel":view["panel"],"window":view["window"]});
    for (field, invalid) in [
        ("window", json!("other")),
        ("revision", json!(0)),
        ("arguments", json!({"instance":"fx"})),
    ] {
        let mut bad = command.clone();
        bad[field] = invalid;
        ui.frame_with(vec![], |studio, ui| {
            studio.automation(ui.ctx(), json!({"events":[{"topic":"ui","data":bad}]}));
        });
        assert!(ui.studio.settings.open);
    }
    ui.frame_with(vec![], |studio, ui| {
        studio.automation(ui.ctx(), json!({"events":[{"topic":"ui","data":command}]}));
    });
    assert!(!ui.studio.settings.open);
}

#[test]
fn close_last_floating_window_refuses_an_unsafe_workspace_event_at_the_top_window() {
    let mut ui = DesktopUi::new();
    ui.studio.settings.open = true;
    ui.settle();
    // Leave the host unobserved. No instance, native surface or worker is created.
    ui.studio.doc.as_mut().unwrap().project = None;
    ui.studio.wrapper.open("fx", 7, true);
    ui.settle();
    let stack = [Target::Settings, Target::Wrapper("fx".into(), 7)];
    assert_eq!(ui.stack(), stack);
    let view = ui
        .studio
        .views
        .iter()
        .find(|v| v["windowFocus"] == true)
        .unwrap();
    let command = json!({"id":Action::CloseLastFloatingWindow.id(), "arguments":{},
        "revision":view["revision"],"panel":view["panel"],"window":view["window"]});
    ui.frame_with(vec![], |studio, ui| {
        studio.automation(ui.ctx(), json!({"events":[{"topic":"ui","data":command}]}));
    });
    assert!(ui.studio.error && ui.studio.settings.open);
    assert_eq!(
        ui.studio.notice,
        "Use the plug-in window's own close button."
    );
    assert_eq!(ui.stack(), stack);
}
