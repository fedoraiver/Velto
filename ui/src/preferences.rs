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

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Desktop {
    pub theme: Appearance,
    pub curves: crate::curves::Settings,
    pub piano_scale: crate::arrangement::PianoScale,
    pub piano_key_presets: velto_protocol::key_map::Presets,
    pub workspace: Workspace,
    pub panels: Library,
    pub mixer: crate::music_controls::Options,
    pub layouts: BTreeMap<String, Workspace>,
    pub keys: Keymap,
    pub keymaps: velto_protocol::keyboard::presets::Presets,
    pub mouse_bindings: Keymap,
    pub layers: Vec<keyboard::Layer>,
    pub midi_bindings: Vec<velto_protocol::midi_learn::Mapping>,
    pub placements: BTreeMap<String, Placement>,
    pub toolbar: Vec<Action>,
    pub grid: f64,
    pub snap_mode: SnapMode,
    pub gestures: Gestures,
    pub sensitivity: f32,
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
            panels: Default::default(),
            mixer: Default::default(),
            layouts: Default::default(),
            keys: keyboard::keys(),
            keymaps: Default::default(),
            mouse_bindings: velto_protocol::mouse::defaults(),
            layers: keyboard::layers(),
            midi_bindings: Vec::new(),
            placements: Default::default(),
            toolbar: actions::toolbar(),
            grid: 0.25,
            snap_mode: SnapMode::Grid,
            gestures: Default::default(),
            sensitivity: 1.,
            extra: BTreeMap::new(),
        }
    }
}
impl Desktop {
    pub fn load(value: Value) -> Result<Self, String> {
        if value.is_null() {
            return Ok(Self::default());
        }
        let drawing_disabled = value.get("mouse_bindings").is_none()
            && value["gestures"]["double_click_draw"] == false;
        let mut result: Self = serde_json::from_value(value).map_err(|e| e.to_string())?;
        if drawing_disabled {
            use velto_protocol::mouse::{Target, local};
            result.mouse_bindings.retain(|b| {
                !matches!(
                    local(&b.command),
                    Some(Target::EmptyLane | Target::EmptyRoll)
                )
            });
        }
        keyboard::identify(&mut result.mouse_bindings)?;
        keyboard::validate(&result.keys, &result.layers)?;
        velto_protocol::midi_learn::validate(&result.midi_bindings)?;
        keyboard::identify(&mut result.keys)?;
        result.keymaps.validate()?;
        result.keymaps.capture(&result.keys)?;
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
            // Older settings encoded "Off" as a zero grid interval.
            result.snap_mode = SnapMode::Continuous;
            result.grid = Self::default().grid;
        } else {
            result.grid = result.grid.min(32.);
        }
        result.piano_scale.normalize();
        velto_protocol::key_map::validate_presets(&result.piano_key_presets)?;
        result.sensitivity = result.sensitivity.clamp(0.1, 4.);
        Ok(result)
    }
}
#[derive(Default)]
pub struct Preferences {
    pub plugins: crate::plugins::Manager,
    pub open: bool,
    pub zh: bool,
    pub file: String,
    pub error: Option<String>,
    pub recent: Vec<String>,
    pub backup_error: Option<String>,
    backups: BackupSettings,
    pending_backups: BackupSettings,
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
fn time_snap_settings_migrate_grid_off_and_preserve_empty_bindings() {
    let mut desktop = Desktop::load(json!({
        "grid":0, "keys":[], "layers":[], "toolbar":[], "future":42,
        "curves":{"grid":{"live":[true,false]}}
    }))
    .unwrap();
    assert_eq!(desktop.snap_mode, SnapMode::Continuous);
    assert!(desktop.grid > 0.);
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
impl Preferences {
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
    pub fn draw(
        &mut self,
        ctx: &Context,
        d: &mut Desktop,
        extensions: &mut Extensions,
        state: &velto_protocol::Status,
        project: Option<&velto_protocol::Project>,
    ) -> Option<Value> {
        let mut open = self.open;
        let zh = self.zh;
        let t = |s: &str| tr(zh, s);
        let mut request = None;
        let available = (ctx.viewport_rect().size() - vec2(36., 76.)).max(vec2(200., 100.));
        egui::Window::new(t("Settings"))
            .id(Id::new("preferences"))
            .open(&mut open)
            .collapsible(false)
            .default_size(vec2(560., 600.).min(available))
            .min_width(420_f32.min(available.x))
            .max_size(available)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
            ScrollArea::vertical().id_salt(self.page).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    for (i, name) in ["General", "Appearance", "Keyboard & Layers", "Toolbar", "Mouse", "Extensions", "MIDI ports", "Plug-ins", "Audio devices"].iter().enumerate() {
                        if ui.add(crate::widgets::Control::new(&d.theme, &t(name))
                            .id(ui.id().with(("settings-page",i))).selected(self.page == i).quiet()).clicked() {
                            self.page = i;
                            self.keyboard.cancel();
                            self.learn.cancel();
                        }
                    }
                });
                ui.separator();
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
                        ui.separator();
                        ui.label(t("Local settings file"));
                        ui.monospace(&self.file);
                        if ui.button(t("Copy path")).clicked(){ui.ctx().copy_text(self.file.clone());}
                        if let Some(e)=&self.error{ui.colored_label(d.theme.warning,e);}
                        ui.separator();
                        if let Some(cmd) = self.backup_controls(ui) {request = Some(cmd);}
                        ui.separator();
                        ui.label(t("Drag a tab to dock it. Double-click to detach. Close its window to dock again."));
                        ui.label(t("Changes save automatically. Project edits go directly to disk."));
                        if ui.button(t("Reset workspace")).clicked(){d.workspace=Workspace::default();}
                    }
                    1=>{
                        ui.collapsing(t("Piano roll scale"), |ui| d.piano_scale.editor(ui,zh));
                        self.appearance.draw(ui,&mut d.theme,&d.panels,zh);
                    }
                    2=>{
                        if ui.button(t("MIDI Learn")).clicked() {self.keyboard.cancel();self.page=6;}
                        self.keyboard.destinations = self.ports.choices(project, zh);
                        self.keyboard.draw(ui,d,zh,extensions);
                    }
                    5=>request=extensions.settings(ui,d,zh),
                    6=>{
                        self.learn.draw(ui,d,extensions,project,&self.ports,zh);
                        ui.separator();
                        request=self.ports.draw(ui,project,zh);
                    }
                    7=>request=self.plugins.draw(ui,zh),
                    8=>request=self.devices.draw(ui,state,project,zh),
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
                    _=>{
                        ui.checkbox(&mut d.gestures.reverse_zoom,t("Reverse wheel zoom"));
                        ui.checkbox(&mut d.gestures.audition_edits,t("Audition note edits"));
                        ui.checkbox(&mut d.gestures.right_erase,t("Right-click erases"));
                        ui.checkbox(&mut d.gestures.shift_bypass_snap,t("Shift bypasses snap"));
                        ui.add(Slider::new(&mut d.sensitivity,0.1..=4.).text(t("Drag sensitivity")));
                        crate::mouse::editor(ui, &mut d.mouse_bindings, extensions, zh);
                    }
                }
            });
        });
        self.open = open;
        if !open {
            self.keyboard.cancel();
            self.learn.cancel();
        }
        request
    }
}
