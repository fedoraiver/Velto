mod cleanup;
mod history;

pub(crate) use cleanup::SettingsCleanup;

use crate::{
    actions::{self, Action, Keymap},
    arrangement::Gestures,
    custom_panels::Library,
    extensions::{Extensions, Placement},
    keyboard,
    layout::{Panel, Workspace},
    theme::{self, Appearance},
    tr,
};
use egui::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use velto_protocol::BackupSettings;
use velto_protocol::time_snap::SnapMode;

const NOTIFICATION_SECONDS: std::ops::RangeInclusive<f32> = 0.0..=5.;

fn notification_duration(seconds: f32) -> f32 {
    let bounded = seconds.clamp(*NOTIFICATION_SECONDS.start(), *NOTIFICATION_SECONDS.end());
    (bounded * 10.).round() / 10.
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Desktop {
    pub theme: Appearance,
    pub curves: crate::curves::Settings,
    pub piano_scale: crate::arrangement::PianoScale,
    pub piano_key_presets: velto_protocol::key_map::Presets,
    pub workspace: Workspace,
    pub(crate) history: history::Settings,
    pub panels: Library,
    pub mixer: crate::music_controls::Options,
    pub(crate) mixer_layouts: crate::panels::mixer::Layouts,
    pub(crate) titlebar: crate::titlebar::Preferences,
    pub(crate) wrapper_layout: crate::wrapper::frame::Layout,
    pub(crate) wrapper_controls: crate::wrapper::controls::Preferences,
    pub auto_start_plugins: bool,
    pub auto_open_plugin_editors: bool,
    pub layouts: BTreeMap<String, Workspace>,
    pub keys: Keymap,
    pub keymaps: velto_protocol::keyboard::presets::Presets,
    pub mouse_bindings: Keymap,
    pub zoom_bindings: Keymap,
    pub layers: Vec<keyboard::Layer>,
    pub midi_bindings: Vec<velto_protocol::midi_learn::Mapping>,
    pub placements: BTreeMap<String, Placement>,
    pub toolbar: Vec<Action>,
    pub grid: f64,
    pub snap_mode: SnapMode,
    pub gestures: Gestures,
    pub sensitivity: f32,
    pub notification_seconds: f32,
    // set_settings replaces desktop as a whole. Preserve other clients' fields.
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}
impl Default for Desktop {
    fn default() -> Self {
        Self {
            theme: Default::default(),
            curves: Default::default(),
            piano_scale: Default::default(),
            piano_key_presets: Default::default(),
            workspace: Default::default(),
            history: Default::default(),
            panels: Default::default(),
            mixer: Default::default(),
            mixer_layouts: Default::default(),
            titlebar: Default::default(),
            wrapper_layout: Default::default(),
            wrapper_controls: Default::default(),
            auto_start_plugins: true,
            auto_open_plugin_editors: true,
            layouts: Default::default(),
            keys: keyboard::keys(),
            keymaps: Default::default(),
            mouse_bindings: velto_protocol::mouse::defaults(),
            zoom_bindings: velto_protocol::keyboard::zoom::defaults(),
            layers: keyboard::layers(),
            midi_bindings: Vec::new(),
            placements: Default::default(),
            toolbar: actions::toolbar(),
            grid: 0.25,
            snap_mode: SnapMode::Grid,
            gestures: Default::default(),
            sensitivity: 1.,
            notification_seconds: 0.5,
            extra: BTreeMap::new(),
        }
    }
}
impl Desktop {
    pub fn load(mut value: Value) -> Result<Self, String> {
        Self::read(&velto_protocol::settings::Reader::default(), &mut value)
    }

    fn read(reader: &velto_protocol::settings::Reader, value: &mut Value) -> Result<Self, String> {
        if value.is_null() {
            return Ok(Self::default());
        }
        let missing_keys = value.get("keys").is_none();
        let missing_mouse = value.get("mouse_bindings").is_none();
        cleanup::prepare(reader, value)?;
        let mut result: Self = reader.read(value)?;
        result.history.validate()?;
        result.keymaps.validate()?;
        if missing_keys {
            result.keys = result.keymaps.current()?;
        }
        if missing_mouse {
            result.mouse_bindings = result.keymaps.current_mouse()?;
        }
        keyboard::identify(&mut result.mouse_bindings)?;
        velto_protocol::keyboard::zoom::validate(&mut result.zoom_bindings)?;
        keyboard::validate(&result.keys, &result.layers)?;
        velto_protocol::midi_learn::validate(&result.midi_bindings)?;
        keyboard::identify(&mut result.keys)?;
        result.keymaps.capture(&result.keys)?;
        result.keymaps.capture_mouse(&result.mouse_bindings)?;
        for layer in &mut result.layers {
            keyboard::identify(&mut layer.bindings)?;
        }
        if !result.panels.valid()
            || !result.workspace.valid(&result.panels)
            || result.layouts.values().any(|w| !w.valid(&result.panels))
        {
            return Err("Invalid workspace".into());
        }
        result.theme.normalize();
        result.curves.normalize();
        if result.grid <= 0. {
            result.grid = Self::default().grid;
        } else {
            result.grid = result.grid.min(32.);
        }
        result.piano_scale.normalize();
        velto_protocol::key_map::validate_presets(&result.piano_key_presets)?;
        result.sensitivity = result.sensitivity.clamp(0.1, 4.);
        result.notification_seconds = notification_duration(result.notification_seconds);
        Ok(result)
    }
}

// Keep the old page IDs for navigation and scroll positions. Both input
// destinations now select the same top-level page.
const KEYBOARD: usize = 2;
const MOUSE: usize = 4;
const MIDI_PORTS: usize = 6;
const AUDIO_DEVICES: usize = 8;
const HISTORY_SETTINGS: usize = 12;
const PAGES: &[(usize, &str)] = &[
    (0, "General"),
    (1, "Appearance"),
    (KEYBOARD, "Input"),
    (3, "Toolbar"),
    (5, "Extensions"),
    (MIDI_PORTS, "MIDI ports"),
    (7, "Plug-ins"),
    (9, "Sessions"),
    (10, "Collaboration"),
    (HISTORY_SETTINGS, "History settings"),
    (11, "Project packages"),
    (AUDIO_DEVICES, "Audio devices"),
];

#[derive(Default)]
pub struct Preferences {
    pub plugins: crate::plugins::Manager,
    sessions: crate::sessions::Sessions,
    collaboration: crate::collaboration::Collaboration,
    pub(crate) packages: crate::package_controls::PackageControls,
    pub open: bool,
    pub zh: bool,
    pub file: String,
    pub error: Option<String>,
    pub recent: Vec<String>,
    pub backup_error: Option<String>,
    backups: BackupSettings,
    pending_backups: BackupSettings,
    history: Option<Box<history::Editor>>,
    pub keyboard: keyboard::Editor,
    pub ports: crate::midi_ports::Ports,
    pub devices: crate::devices::Editor,
    pub learn: crate::midi_learn::Editor,
    page: usize,
    pub layout_name: String,
    appearance: theme::Editor,
}

#[cfg(test)]
#[test]
fn invalid_grid_preserves_snap_mode_and_empty_bindings() {
    let mut desktop = Desktop::load(json!({
        "grid":0, "keys":[], "layers":[], "toolbar":[], "future":42,
        "curves":{"grid":{"live":[true,false]}}
    }))
    .unwrap();
    assert_eq!(desktop.snap_mode, SnapMode::Grid);
    assert_eq!(desktop.grid, Desktop::default().grid);
    assert_eq!(
        Desktop::load(json!({"grid":-1,"snap_mode":"continuous"}))
            .unwrap()
            .snap_mode,
        SnapMode::Continuous
    );
    desktop.grid = 0.5;
    for mode in SnapMode::ALL {
        desktop.snap_mode = mode;
        let wire = serde_json::to_value(&desktop).unwrap();
        assert_eq!(wire["grid"], 0.5);
        assert_eq!(wire["future"], 42);
        for key in ["keys", "layers", "toolbar"] {
            assert_eq!(wire[key], json!([]));
        }
        assert_eq!(wire["curves"]["grid"]["follow_timeline"], false);
        assert!(Desktop::load(wire).unwrap() == desktop);
    }
    assert!(desktop.gestures.bypass_snap(Modifiers::SHIFT));
    desktop.gestures.shift_bypass_snap = false;
    assert!(!desktop.gestures.bypass_snap(Modifiers::SHIFT));
}
#[cfg(test)]
#[test]
fn settings_pages_keep_the_navigation_and_dragged_frame_in_place() {
    let ctx = Context::default();
    let mut settings = Preferences {
        open: true,
        file: "long-folder/".repeat(100),
        ..Default::default()
    };
    let mut desktop = Desktop::default();
    let mut extensions = Extensions::default();
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(940., 690.));
    let mut frame = |page, events| {
        settings.page = page;
        let mut out = ctx.run_ui(
            RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ui| {
                settings.draw(
                    ui.ctx(),
                    &mut desktop,
                    &mut extensions,
                    &Default::default(),
                    None,
                    false,
                );
            },
        );
        out.textures_delta.clear();
        let rect = ctx.memory(|m| m.area_rect(Id::new("preferences"))).unwrap();
        let tab = out.shapes.iter().find_map(|s| match &s.shape {
            Shape::Text(text) if text.galley.text() == "General" => Some(text.pos),
            _ => None,
        });
        (rect, tab)
    };
    frame(0, vec![]);
    frame(0, vec![]);
    let original = frame(0, vec![]);
    assert!(original.1.is_some() && screen.contains_rect(original.0));
    for &(page, _) in PAGES {
        assert_eq!(frame(page, vec![]), original, "page {page}");
    }
    let start = original.0.center_top() + vec2(0., 15.);
    let delta = vec2(60., 12.);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        pressed,
        button: PointerButton::Primary,
        modifiers: Modifiers::NONE,
    };
    frame(0, vec![Event::PointerMoved(start), button(start, true)]);
    frame(0, vec![Event::PointerMoved(start + delta)]);
    frame(0, vec![button(start + delta, false)]);
    let dragged = frame(3, vec![]);
    assert_eq!(dragged.0, original.0.translate(delta));
    assert_eq!(dragged.1, original.1.map(|p| p + delta));
    let over_page = dragged.0.center();
    let scroll = Event::MouseWheel {
        phase: TouchPhase::Move,
        unit: MouseWheelUnit::Point,
        delta: vec2(0., -160.),
        modifiers: Modifiers::NONE,
    };
    frame(3, vec![Event::PointerMoved(over_page), scroll]);
    assert_eq!(frame(3, vec![]), dragged);
    assert_eq!(frame(0, vec![]), dragged);
}

#[cfg(test)]
pub(crate) fn click_input(ctx: &Context, label: &str, mut draw: impl FnMut(&mut Ui)) {
    let mut frame = |events| {
        let mut output = ctx.run_ui(
            RawInput {
                events,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(820., 1150.))),
                ..Default::default()
            },
            |ui| draw(ui),
        );
        output.textures_delta.clear();
        output.shapes
    };
    frame(vec![]);
    let pos = frame(vec![])
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(text) if text.galley.text() == label => {
                Some(text.pos + text.galley.rect.center().to_vec2())
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("Missing input control '{label}'"));
    for pressed in [true, false] {
        frame(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]);
    }
}

#[cfg(test)]
#[test]
fn input_page_keeps_both_legacy_destinations_and_midi_learn_navigation() {
    assert_eq!(
        PAGES.iter().filter(|(_, label)| *label == "Input").count(),
        1
    );
    assert!(!PAGES.iter().any(|(page, _)| *page == MOUSE));
    let ctx = Context::default();
    let mut settings = Preferences {
        page: 2,
        ..Default::default()
    };
    let mut d = Desktop::default();
    let original = d.clone();
    let mut extensions = Extensions::default();
    let mut click = |settings: &mut Preferences, d: &mut Desktop, label: &str| {
        click_input(&ctx, label, |ui| {
            settings.input(ui, d, &mut extensions, None)
        });
    };
    click(&mut settings, &mut d, "Mouse");
    assert_eq!(settings.page, 4);
    click(&mut settings, &mut d, "Reverse wheel zoom");
    assert_ne!(d.gestures.reverse_zoom, original.gestures.reverse_zoom);
    click(&mut settings, &mut d, "Clear mouse bindings");
    assert!(d.mouse_bindings.is_empty());
    assert!(d.keymaps.current_mouse().unwrap().is_empty());
    click(&mut settings, &mut d, "Keyboard & Layers");
    assert_eq!(settings.page, 2);
    assert_eq!(d.keys, original.keys);
    assert_eq!(d.layers, original.layers);
    assert!(Desktop::load(json!(d)).unwrap().mouse_bindings.is_empty());
    click(&mut settings, &mut d, "MIDI Learn");
    assert_eq!(settings.page, 6);
}

impl Preferences {
    fn input(
        &mut self,
        ui: &mut Ui,
        d: &mut Desktop,
        extensions: &mut Extensions,
        project: Option<&velto_protocol::Project>,
    ) {
        let zh = self.zh;
        let t = |s: &str| tr(zh, s);
        self.keyboard
            .draw_presets(ui, d, zh, extensions, self.page == MOUSE);
        ui.horizontal_wrapped(|ui| {
            for (page, label) in [(KEYBOARD, "Keyboard & Layers"), (MOUSE, "Mouse")] {
                if ui
                    .selectable_value(&mut self.page, page, t(label))
                    .changed()
                {
                    self.keyboard.cancel();
                }
            }
            if ui.button(t("MIDI Learn")).clicked() {
                self.keyboard.cancel();
                self.page = MIDI_PORTS;
            }
        });
        ui.separator();
        match self.page {
            KEYBOARD => {
                self.keyboard.destinations = self.ports.choices(project, zh);
                self.keyboard.draw(ui, d, zh, extensions);
            }
            MOUSE => {
                ui.checkbox(&mut d.gestures.reverse_zoom, t("Reverse wheel zoom"));
                ui.checkbox(&mut d.gestures.audition_edits, t("Audition note edits"));
                ui.checkbox(&mut d.gestures.right_erase, t("Right-click erases"));
                ui.checkbox(&mut d.gestures.shift_bypass_snap, t("Shift bypasses snap"));
                ui.add(Slider::new(&mut d.sensitivity, 0.1..=4.).text(t("Drag sensitivity")));
                d.gestures.drag_controls(ui, zh);
                crate::zoom_bindings::editor(ui, d, zh);
                self.keyboard.draw_mouse(ui, d, zh, extensions);
            }
            _ => {}
        }
    }

    pub fn load_backups(&mut self, policy: BackupSettings) {
        if self.backups != policy {
            self.backups = policy;
            self.pending_backups = policy;
        }
    }

    fn backup_controls(&mut self, ui: &mut Ui) -> Option<Value> {
        let zh = self.zh;
        let t = |s: &str| tr(zh, s);
        let policy = &mut self.pending_backups;
        ui.checkbox(&mut policy.enabled, t("Automatic backups"));
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Interval (seconds)"));
            ui.add(DragValue::new(&mut policy.interval_seconds).range(1..=86400));
            ui.label(t("Copies per project"));
            ui.add(DragValue::new(&mut policy.keep).range(1..=100));
        });
        if let Some(error) = &self.backup_error {
            ui.colored_label(ui.visuals().warn_fg_color, error);
        }
        let changed = *policy != self.backups && self.error.is_none();
        ui.add_enabled(changed, Button::new(t("Apply backup settings")))
            .clicked()
            .then(|| json!({"op":"set_settings","backups":policy}))
    }

    pub fn layouts(
        &mut self,
        ui: &mut Ui,
        d: &mut Desktop,
        windows: &mut crate::detached::Windows,
    ) {
        let t = |s: &str| tr(self.zh, s);
        for (p, label) in [
            (Panel::Piano, "Compose"),
            (Panel::Mixer, "Mix"),
            (Panel::Source, "Code"),
        ] {
            if ui.button(t(label)).clicked() {
                d.workspace = Workspace::preset(p);
                ui.close();
            }
        }
        ui.separator();
        let mut remove = None;
        for (name, layout) in &d.layouts {
            ui.horizontal(|ui| {
                if ui.button(name).clicked() {
                    d.workspace = layout.clone();
                    windows.restore_layout();
                    ui.close();
                }
                if ui
                    .small_button("×")
                    .on_hover_text(t("Delete layout"))
                    .clicked()
                {
                    remove = Some(name.clone());
                }
            });
        }
        if let Some(name) = remove {
            d.layouts.remove(&name);
        }
        crate::widgets::text_field(
            ui,
            TextEdit::singleline(&mut self.layout_name)
                .hint_text(t("Layout name"))
                .desired_width(160.)
                .char_limit(48),
        );
        if ui
            .add_enabled(
                !self.layout_name.trim().is_empty(),
                Button::new(t("Save layout")),
            )
            .clicked()
        {
            let mut layout = d.workspace.clone();
            windows.snapshot(&mut layout.windows);
            d.layouts.insert(self.layout_name.trim().to_owned(), layout);
            self.layout_name.clear();
            ui.close();
        }
    }
    pub(crate) fn session_response(&mut self, op: &str, reply: &Value) {
        self.collaboration.response(op, reply);
        if matches!(
            op,
            "list_participants" | "set_participant" | "follow_selection"
        ) {
            self.sessions.response(op, reply);
        }
    }
    pub(crate) fn sync_session(&mut self, id: Option<&str>, package: &Value) {
        self.sessions.sync(id);
        self.sessions.package(package);
        self.collaboration.sync(id);
        self.collaboration.observe_draft(&package["draft"]);
        self.packages.sync(package);
    }
    pub fn draw(
        &mut self,
        ctx: &Context,
        d: &mut Desktop,
        extensions: &mut Extensions,
        state: &velto_protocol::Status,
        document: Option<&velto_protocol::Document>,
        connected: bool,
    ) -> Option<Value> {
        let project = document.and_then(|d| d.project.as_ref());
        let mut open = self.open;
        let zh = self.zh;
        let t = |s: &str| tr(zh, s);
        let mut request = None;
        let bounds = ctx.content_rect();
        let available = (bounds.size() - vec2(36., 76.))
            .max(vec2(200., 140.))
            .min(bounds.size());
        let initial = Rect::from_center_size(bounds.center(), vec2(610., 600.).min(available));
        let window = egui::Window::new(t("Settings"))
            .id(Id::new("preferences"))
            .default_rect(initial)
            .min_size(vec2(420., 280.).min(available))
            .max_size(available)
            .constrain_to(bounds);
        let frame = Frame::window(&ctx.global_style());
        crate::detached::show_window(ctx, window, frame, &mut open, |ui| {
            // Navigation is part of the window, independent of each page's
            // scroll position and minimum content width.
            ui.horizontal_wrapped(|ui| {
                for &(i, name) in PAGES {
                    let selected = self.page == i || (self.page == MOUSE && i == KEYBOARD);
                    let label = t(name);
                    let tab = crate::widgets::Control::new(&d.theme, &label)
                        .id(ui.id().with(("settings-page", i)))
                        .selected(selected)
                        .quiet();
                    if ui.add(tab).clicked() && !selected {
                        self.page = i;
                        self.keyboard.cancel();
                        self.learn.cancel();
                    }
                }
            });
            ui.separator();
            ScrollArea::both().id_salt(("settings-content", self.page))
                    .auto_shrink([false, false])
                    .min_scrolled_height(0.)
                    .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                match self.page {
                    0=>{
                        ui.horizontal(|ui|{
                            ui.label(t("Language"));
                            for (select,name) in [(false,"English".to_string()),(true,tr(true,"Simplified Chinese"))]{
                                if ui.selectable_label(select==zh,name).clicked() && select!=zh {
                                    request=Some(json!({"op":"set_settings","language":if select{"zh"}else{"en"}}));
                                }
                            }
                        });
                        ui.horizontal_wrapped(|ui| {
                            ui.label(t("Notification duration (seconds)"));
                            if ui.add(DragValue::new(&mut d.notification_seconds)
                                .speed(0.1)
                                .fixed_decimals(1)
                                .range(NOTIFICATION_SECONDS)).changed() {
                                d.notification_seconds = notification_duration(d.notification_seconds);
                            }
                            ui.weak(t("Set to 0 to hide message bubbles."));
                        });
                        ui.separator();
                        ui.label(t("Local settings file"));
                        ui.monospace(crate::widgets::display_path(&self.file));
                        if ui.button(t("Copy path")).clicked(){ui.ctx().copy_text(self.file.clone());}
                        if let Some(e)=&self.error{ui.colored_label(d.theme.warning,e);}
                        ui.separator();
                        if let Some(cmd) = self.backup_controls(ui) {request = Some(cmd);}
                        ui.separator();
                        ui.label(t("Drag a tab to dock it. Double-click to detach. Close its window to dock again."));
                        ui.label(t("Preferences save automatically. Commit project edits explicitly."));
                        if ui.button(t("Reset workspace")).clicked(){d.workspace=Workspace::default();}
                    }
                    1=>{
                        ui.collapsing(t("Piano roll scale"), |ui| d.piano_scale.editor(ui,zh));
                        d.titlebar.ui(ui,zh);
                        self.appearance.draw(ui,&mut d.theme,&d.panels,zh);
                    }
                    KEYBOARD | MOUSE => self.input(ui, d, extensions, project),
                    HISTORY_SETTINGS => self.history_controls(ui, &mut d.history),
                    5=>request=extensions.settings(ui,d,zh),
                    MIDI_PORTS | AUDIO_DEVICES if !connected => {
                        ui.label(t("Reconnect to the engine to use device controls."));
                    }
                    MIDI_PORTS=>{
                        self.learn.draw(ui,d,extensions,project,&self.ports,zh);
                        ui.separator();
                        self.ports.picker(ui,project,zh);
                    }
                    10=>{if let Some(doc)=document.filter(|_|connected){request=self.collaboration.show_with_status(ui,doc,zh,state);}}
                    11=>{request=self.packages.show(ui,document,zh);}
                    9=>{if let Some(doc)=document{request=self.sessions.show(ui,doc,zh);}}
                    7=>{
                        ui.checkbox(&mut d.auto_start_plugins,t("Automatically start plug-ins after adding or replacing them"));
                        ui.add_enabled_ui(d.auto_start_plugins,|ui|{
                            ui.checkbox(&mut d.auto_open_plugin_editors,t("Automatically open the editor after adding or replacing a plug-in"));
                        });
                        ui.separator();
                        self.plugins.product_settings(ui,d,zh);
                        request=self.plugins.draw(ui,zh);
                    }
                    AUDIO_DEVICES=>request=self.devices.draw(ui,state,project,zh),
                    3=>{
                        if ui.button(t("Reset toolbar")).clicked(){d.toolbar=actions::toolbar();}
                        for (i,a) in d.toolbar.clone().into_iter().enumerate(){
                            ui.horizontal(|ui|{
                                if ui.add_enabled(i>0,Button::new("↑")).clicked(){d.toolbar.swap(i,i-1);}
                                if ui.add_enabled(i+1<d.toolbar.len(),Button::new("↓")).clicked(){d.toolbar.swap(i,i+1);}
                                if ui.small_button("×").clicked(){d.toolbar.remove(i);}
                                ui.label(t(a.name()));
                            });
                        }
                        ui.separator();
                        ui.horizontal_wrapped(|ui|{
                            for &(a,name,_) in actions::CATALOG{if !d.toolbar.contains(&a)&&ui.button(format!("+ {}",t(name))).clicked(){d.toolbar.push(a);}}
                        });
                    }
                    _ => self.page = 0,
                }
            });
        });
        self.open = open;
        if !open {
            self.history = None;
            self.keyboard.cancel();
            self.learn.cancel();
        }
        request
    }
}
