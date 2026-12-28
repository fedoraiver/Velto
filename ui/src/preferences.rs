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

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Desktop {
    pub theme: Appearance,
    pub workspace: Workspace,
    pub panels: Library,
    pub mixer: crate::music_controls::Options,
    pub layouts: BTreeMap<String, Workspace>,
    pub keys: Keymap,
    pub layers: Vec<keyboard::Layer>,
    pub placements: BTreeMap<String, Placement>,
    pub toolbar: Vec<Action>,
    pub grid: f64,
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
            workspace: Default::default(),
            panels: Default::default(),
            mixer: Default::default(),
            layouts: Default::default(),
            keys: keyboard::keys(),
            layers: keyboard::layers(),
            placements: Default::default(),
            toolbar: actions::toolbar(),
            grid: 0.25,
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
        let mut result: Self = serde_json::from_value(value).map_err(|e| e.to_string())?;
        keyboard::validate(&result.keys, &result.layers)?;
        keyboard::identify(&mut result.keys)?;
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
        result.grid = result.grid.clamp(0., 32.);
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
    pub keyboard: keyboard::Editor,
    pub ports: crate::midi_ports::Ports,
    pub devices: crate::devices::Editor,
    page: usize,
    pub layout_name: String,
    appearance: theme::Editor,
}
impl Preferences {
    pub fn layouts(&mut self, ui: &mut Ui, d: &mut Desktop) {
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
        ui.add(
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
            d.layouts
                .insert(self.layout_name.trim().to_owned(), d.workspace.clone());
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
                        if ui.selectable_value(&mut self.page, i, t(name)).clicked() {
                            self.keyboard.cancel();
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
                        ui.label(t("Drag a tab to dock it. Double-click to detach. Close its window to dock again."));
                        ui.label(t("Changes save automatically. Project edits go directly to disk."));
                        if ui.button(t("Reset workspace")).clicked(){d.workspace=Workspace::default();}
                    }
                    1=>self.appearance.draw(ui,&mut d.theme,&d.panels,zh),
                    2=>{
                        self.keyboard.destinations = self.ports.choices(project, zh);
                        self.keyboard.draw(ui,d,zh,extensions);
                    }
                    5=>request=extensions.settings(ui,d,zh),
                    6=>request=self.ports.draw(ui,project,zh),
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
                        ui.checkbox(&mut d.gestures.right_erase,t("Right-click erases"));
                        ui.checkbox(&mut d.gestures.double_click_draw,t("Double-click to draw"));
                        ui.checkbox(&mut d.gestures.shift_bypass_snap,t("Shift bypasses snap"));
                        ui.add(Slider::new(&mut d.sensitivity,0.1..=4.).text(t("Drag sensitivity")));
                    }
                }
            });
        });
        self.open = open;
        if !open {
            self.keyboard.cancel();
        }
        request
    }
}
