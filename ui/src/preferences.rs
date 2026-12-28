use crate::{
    actions::{self, Action, Keymap},
    arrangement::Gestures,
    custom_panels::Library,
    extensions::{Extensions, Placement},
    keyboard,
    layout::{Panel, Workspace},
    theme::Theme,
    tr,
};
use egui::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use velto_protocol::BackupSettings;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Desktop {
    pub theme: Theme,
    pub curves: crate::curves::Settings,
    pub workspace: Workspace,
    pub panels: Library,
    pub layouts: BTreeMap<String, Workspace>,
    pub keys: Keymap,
    pub layers: Vec<keyboard::Layer>,
    pub midi_bindings: Vec<velto_protocol::midi_learn::Mapping>,
    pub placements: BTreeMap<String, Placement>,
    pub toolbar: Vec<Action>,
    pub grid: f64,
    pub gestures: Gestures,
    pub sensitivity: f32,
}
impl Default for Desktop {
    fn default() -> Self {
        Self {
            theme: Default::default(),
            curves: Default::default(),
            workspace: Default::default(),
            panels: Default::default(),
            layouts: Default::default(),
            keys: keyboard::keys(),
            layers: keyboard::layers(),
            midi_bindings: Vec::new(),
            placements: Default::default(),
            toolbar: actions::toolbar(),
            grid: 0.25,
            gestures: Default::default(),
            sensitivity: 1.,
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
        velto_protocol::midi_learn::validate(&result.midi_bindings)?;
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
        result.curves.normalize();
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
    pub backup_error: Option<String>,
    backups: BackupSettings,
    pending_backups: BackupSettings,
    pub keyboard: keyboard::Editor,
    pub ports: crate::midi_ports::Ports,
    pub devices: crate::devices::Editor,
    pub learn: crate::midi_learn::Editor,
    page: usize,
    pub layout_name: String,
    buffer: String,
    message: String,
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
        egui::Window::new(t("Settings")).id(Id::new("preferences")).open(&mut open).collapsible(false).default_size(vec2(544.,430.)).min_width(420.).anchor(Align2::CENTER_CENTER,Vec2::ZERO).show(ctx,|ui|{
            ui.horizontal_wrapped(|ui|{
                for (i,name) in ["General","Appearance","Keyboard & Layers","Toolbar","Mouse","Extensions","MIDI ports","Plug-ins","Audio devices"].iter().enumerate(){
                    if ui.selectable_value(&mut self.page,i,t(name)).clicked() {self.keyboard.cancel();self.learn.cancel();self.message.clear();}
                }
            });
            ui.separator();
            ScrollArea::vertical().id_salt(self.page).max_height((ctx.viewport_rect().height()-160.).clamp(160.,480.)).show(ui,|ui|{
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
                        let v=&mut d.theme;
                        Grid::new("palette").num_columns(4).spacing(vec2(12.,5.)).show(ui,|ui|{
                            for (i,(key,c)) in [
                                ("Background",&mut v.bg),("Panel",&mut v.panel),("Control",&mut v.raised),("Divider",&mut v.line),
                                ("Text",&mut v.text),("Secondary",&mut v.muted),("Accent",&mut v.accent),("Meter",&mut v.success),("Warning",&mut v.warning)
                            ].into_iter().enumerate(){
                                ui.label(t(key));ui.color_edit_button_srgba(c);if i%2==1{ui.end_row();}
                            }
                        });
                        ui.separator();
                        ui.add(Slider::new(&mut v.zoom_percent,crate::theme::ZOOM_PERCENT).suffix("%").text(t("Interface zoom")));
                        ui.add(Slider::new(&mut v.font,10.0..=20.).text(t("Font size")));
                        ui.add(Slider::new(&mut v.radius,0..=12).text(t("Corner radius")));
                        ui.add(Slider::new(&mut v.padding,2.0..=12.).text(t("Spacing")));
                        ui.add(Slider::new(&mut v.row,38.0..=152.).text(t("Track height")));
                        ui.add(Slider::new(&mut v.piano_row,10.0..=30.).text(t("Piano row height")));ui.checkbox(&mut v.velocity_lane,t("Velocity lane"));ui.add(Slider::new(&mut v.strip,92.0..=190.).text(t("Mixer width")));
                        ui.add(Slider::new(&mut v.fader,12.0..=40.).text(t("Fader width")));
                        ui.horizontal(|ui|{
                            if ui.button(t("Reset theme")).clicked(){*v=Theme::default();}
                            if ui.button(t("Copy theme JSON")).clicked(){
                                self.buffer=serde_json::to_string_pretty(&v).unwrap();ui.ctx().copy_text(self.buffer.clone());
                            }
                            if ui.button(t("Apply JSON")).clicked(){
                                match serde_json::from_str::<Theme>(&self.buffer) {
                                    Ok(mut theme)=>{theme.normalize();*v=theme;self.message.clear();}
                                    Err(e)=>self.message=e.to_string()
                                }
                            }
                        });
                        ui.add(TextEdit::multiline(&mut self.buffer).code_editor().desired_rows(3).desired_width(f32::INFINITY).hint_text(t("Paste theme JSON")));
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
                        ui.checkbox(&mut d.gestures.right_erase,t("Right-click erases"));
                        ui.checkbox(&mut d.gestures.double_click_draw,t("Double-click to draw"));
                        ui.checkbox(&mut d.gestures.shift_bypass_snap,t("Shift bypasses snap"));
                        ui.add(Slider::new(&mut d.sensitivity,0.1..=4.).text(t("Drag sensitivity")));
                    }
                }
                if self.page==1&&!self.message.is_empty(){ui.colored_label(d.theme.warning,&self.message);}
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
