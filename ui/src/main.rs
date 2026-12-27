mod arrangement;
mod editor;
mod remote;

use bevy::{
    prelude::{
        App, Camera2d, Commands, DefaultPlugins, Local, PluginGroup, Res, Result, Startup, Window,
        WindowPlugin, default,
    },
    winit::{UpdateMode, WinitSettings},
};
use bevy_egui::{EguiContexts, EguiPlugin, EguiPrimaryContextPass, egui::*};
use editor::{Draft, Palette};
use remote::{Event, Remote};
use serde_json::{Value, json};
use std::time::Duration;
use velto_protocol::{DEFAULT_PORT, Document, Status};

const BG: Color32 = Color32::from_rgb(16, 18, 24);
const PANEL: Color32 = Color32::from_rgb(24, 27, 36);
const LINE: Color32 = Color32::from_rgb(42, 46, 59);
const INK: Color32 = Color32::from_rgb(235, 237, 246);
const MUTED: Color32 = Color32::from_rgb(151, 158, 179);
const LILAC: Color32 = Color32::from_rgb(172, 158, 255);
const ACCENT: Color32 = Color32::from_rgb(105, 84, 211);
const GREEN: Color32 = Color32::from_rgb(110, 228, 181);
const WARNING: Color32 = Color32::from_rgb(255, 171, 118);

fn labels(zh: bool) -> impl Fn(&'static str, &'static str) -> &'static str {
    move |chinese, english| if zh { chinese } else { english }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let port = match args.next().as_deref() {
        None => DEFAULT_PORT,
        Some("--port") => args
            .next()
            .and_then(|n| n.parse().ok())
            .filter(|p| *p > 0)
            .unwrap_or_else(|| {
                eprintln!("Expected a port between 1 and 65535");
                std::process::exit(1)
            }),
        _ => {
            println!("velto-ui [--port 47351]");
            return;
        }
    };
    App::new()
        .insert_resource(Remote::start(port))
        .insert_resource(WinitSettings {
            focused_mode: UpdateMode::reactive_low_power(Duration::from_millis(32)),
            unfocused_mode: UpdateMode::reactive_low_power(Duration::from_millis(95)),
        })
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Velto   /   Studio".into(),
                resolution: (1320, 840).into(),
                resize_constraints: bevy::window::WindowResizeConstraints {
                    min_width: 780.,
                    min_height: 550.,
                    ..default()
                },
                ..default()
            }),
            ..default()
        }))
        .add_plugins(EguiPlugin::default())
        .add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
        })
        .add_systems(EguiPrimaryContextPass, render)
        .run();
}

#[derive(Default, PartialEq)]
enum Tab {
    #[default]
    Piano,
    Text,
    Api,
}
#[derive(Default)]
struct Studio {
    settings: Preferences,
    doc: Option<Box<Document>>,
    state: Status,
    draft: Draft,
    palette: Palette,
    tab: Tab,
    offline: Option<String>,
    notice: String,
    error: bool,
    initialized: bool,
}

#[derive(Default)]
struct Preferences {
    open: bool,
    zh: bool,
    file: String,
    error: Option<String>,
}
impl Preferences {
    fn draw(&mut self, ctx: &Context) -> Option<Value> {
        let t = labels(self.zh);
        let mut pending = None;
        bevy_egui::egui::Window::new(t("设置", "Settings"))
            .id("preferences".into())
            .open(&mut self.open)
            .resizable(false)
            .collapsible(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .default_width(418.)
            .frame(
                Frame::window(&ctx.style_of(Theme::Dark))
                    .fill(PANEL)
                    .inner_margin(20),
            )
            .show(ctx, |ui| {
                ui.set_width(415.);
                ui.spacing_mut().item_spacing = vec2(10., 12.);
                ui.add_space(4.);
                ui.horizontal(|ui| {
                    ui.add_sized(
                        [112., 30.],
                        Label::new(RichText::new(t("语言", "Language")).size(15.)),
                    );
                    for (zh, name) in [(false, "English"), (true, "简体中文")] {
                        if ui
                            .add(Button::selectable(self.zh == zh, name).min_size(vec2(120., 32.)))
                            .clicked()
                            && self.zh != zh
                        {
                            pending =
                                Some(json!({"op":"set_settings","language":if zh{"zh"}else{"en"}}));
                        }
                    }
                });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(t("本机配置文件", "Local settings file"));
                    if ui.small_button(t("复制路径", "Copy path")).clicked() {
                        ui.ctx().copy_text(self.file.clone());
                    }
                });
                ui.add(Label::new(RichText::new(&self.file).monospace().color(MUTED)).wrap());
                if let Some(error) = &self.error {
                    ui.colored_label(WARNING, error);
                } else {
                    ui.colored_label(
                        GREEN,
                        t(
                            "更改自动保存，修改文件后也会自动载入。",
                            "Changes save automatically. File edits reload live.",
                        ),
                    );
                }
            });
        pending
    }
}

fn style(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    let paths = [
        "C:/Windows/Fonts/msyh.ttc",
        "/System/Library/Fonts/PingFang.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    ];
    if let Some(bytes) = paths.iter().find_map(|path| std::fs::read(path).ok()) {
        fonts
            .font_data
            .insert("CJK".into(), FontData::from_owned(bytes).into());
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            fonts.families.entry(family).or_default().push("CJK".into());
        }
        ctx.set_fonts(fonts);
    }
    let mut v = Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = PANEL;
    v.faint_bg_color = PANEL;
    v.extreme_bg_color = Color32::from_rgb(12, 14, 20);
    v.override_text_color = Some(INK);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1., LINE);
    v.widgets.inactive.weak_bg_fill = LINE;
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(60, 62, 81);
    v.selection.bg_fill = ACCENT;
    ctx.set_visuals(v);
}

fn logo(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(97., 34.), Sense::hover());
    let at = |x: f32, y: f32| r.left_center() + vec2(x, y);
    let p = ui.painter();
    p.add(Shape::convex_polygon(
        vec![at(0., -10.), at(8., -10.), at(15., 3.), at(11., 11.)],
        Color32::from_rgb(106, 165, 255),
        Stroke::NONE,
    ));
    p.add(Shape::convex_polygon(
        vec![at(11., 11.), at(22., -10.), at(30., -10.), at(19., 11.)],
        LILAC,
        Stroke::NONE,
    ));
    p.text(
        at(37., -1.),
        Align2::LEFT_CENTER,
        "Velto",
        FontId::proportional(23.),
        INK,
    );
}
fn transport_button(ui: &mut Ui, play: bool, active: bool) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(39., 33.), Sense::click());
    let p = ui.painter();
    let fill = if play {
        if resp.hovered() { LILAC } else { ACCENT }
    } else if resp.hovered() {
        LINE
    } else {
        PANEL
    };
    p.rect_filled(r, 7, fill);
    let c = r.center();
    if !play {
        p.rect_filled(Rect::from_center_size(c, vec2(11., 11.)), 2, INK);
    } else if active {
        for x in [-3., 3.] {
            p.rect_filled(
                Rect::from_center_size(c + vec2(x, 0.), vec2(3., 13.)),
                1,
                INK,
            );
        }
    } else {
        p.add(Shape::convex_polygon(
            vec![c + vec2(-4., -7.), c + vec2(7., 0.), c + vec2(-4., 7.)],
            INK,
            Stroke::NONE,
        ));
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}
fn toolbar(
    ui: &mut Ui,
    doc: &Document,
    s: &Status,
    online: bool,
    prefs: &mut Preferences,
) -> Option<Value> {
    let t = labels(prefs.zh);
    let mut out = None;
    let project = doc.project.as_ref();
    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 9.;
        logo(ui);
        ui.separator();
        let title = project.map_or(t("未载入", "No project"), |p| p.title.as_str());
        let width = (ui.available_width() - 816.).clamp(75., 220.);
        ui.add_sized(
            [width, 28.],
            Label::new(RichText::new(title).strong().size(17.)).truncate(),
        )
        .on_hover_text(title);
        ui.separator();
        if transport_button(ui, true, s.playing)
            .on_hover_text(t("播放 / 暂停    Space", "Play / Pause    Space"))
            .clicked()
        {
            out = Some(json!({"op":if s.playing{"pause"}else{"play"}}));
        }
        if transport_button(ui, false, false)
            .on_hover_text(t("停止并返回开头", "Stop and rewind"))
            .clicked()
        {
            out = Some(json!({"op":"stop"}));
        }
        if ui
            .add(
                Button::selectable(
                    s.looping,
                    RichText::new(t("循环", "Loop")).color(if s.looping { INK } else { MUTED }),
                )
                .min_size(vec2(48., 31.)),
            )
            .clicked()
        {
            out = Some(json!({"op":"loop","enabled":!s.looping}));
        }
        if let Some(p) = project {
            let bar = p.meter.0 as f64;
            let beat = s.beat;
            let pos = format!(
                "{:03}.{:02}.{:02}",
                (beat / bar) as u32 + 1,
                (beat % bar) as u32 + 1,
                (beat.fract() * 100.) as u32
            );
            Frame::new()
                .inner_margin(Margin::symmetric(13, 6))
                .fill(BG)
                .corner_radius(6)
                .show(ui, |ui| {
                    ui.label(RichText::new(pos).monospace().size(18.).color(LILAC));
                });
            ui.label(RichText::new(format!("{} BPM", p.tempo)).size(14.));
            ui.colored_label(MUTED, format!("{}/{}", p.meter.0, p.meter.1));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .add(Button::new(t("设置", "Settings")).min_size(vec2(76., 31.)))
                .clicked()
            {
                prefs.open = true;
            }
            if ui.available_width() > 210. {
                ui.colored_label(
                    if online { GREEN } else { WARNING },
                    if online {
                        t("已连接", "Connected")
                    } else {
                        t("重连中", "Reconnecting")
                    },
                );
                let (r, _) = ui.allocate_exact_size(vec2(8., 8.), Sense::hover());
                ui.painter()
                    .circle_filled(r.center(), 3.6, if online { GREEN } else { WARNING });
                ui.add_space(9.);
            }
            if ui.available_width() < 98. {
                return;
            }
            for (op, name, enabled) in [
                ("redo", t("重做", "Redo"), s.can_redo),
                ("undo", t("撤销", "Undo"), s.can_undo),
            ] {
                if ui
                    .add_enabled(enabled, Button::new(name).frame(false))
                    .clicked()
                {
                    out = Some(json!({"op":op,"revision":doc.revision}));
                }
            }
        });
    });
    out
}

impl Studio {
    fn receive(&mut self, remote: &Remote) {
        while let Some(event) = remote.receive() {
            match event {
                Event::Preferences {
                    tools,
                    zh,
                    file,
                    error,
                } => {
                    self.palette.tools = tools;
                    self.settings.zh = zh;
                    self.settings.file = file;
                    self.settings.error = error;
                }
                Event::Offline(msg) => self.offline = Some(msg),
                Event::Snapshot(doc, status) => {
                    self.offline = None;
                    self.state = status;
                    if let Some(doc) = doc {
                        self.draft.update(&doc);
                        self.doc = Some(doc);
                        self.error = false;
                        self.notice.clear();
                    }
                }
                Event::Response(reply) => {
                    self.error = reply["ok"] != true;
                    let t = labels(self.settings.zh);
                    self.notice = if self.error {
                        reply["error"]
                            .as_str()
                            .unwrap_or(t("操作失败", "Operation failed"))
                            .to_string()
                    } else if reply["result"]["valid"] == true {
                        t("校验通过", "Valid project").into()
                    } else {
                        String::new()
                    };
                    self.palette.output = serde_json::to_string_pretty(&reply).unwrap_or_default();
                }
            }
        }
    }
    fn draw(&mut self, ui: &mut Ui, port: u16) -> Option<Value> {
        let zh = self.settings.zh;
        let t = labels(zh);
        ui.spacing_mut().item_spacing = vec2(0., 0.);
        let Some(doc) = &self.doc else {
            ui.vertical_centered(|ui|{
                ui.add_space(ui.available_height()*0.38);
                ui.heading(t("Velto  /  等待引擎","Velto  /  Waiting for engine"));
                ui.add_space(16.);
                ui.colored_label(MUTED,format!("{} 127.0.0.1:{port}",t("正在连接","Connecting to")));
                ui.colored_label(MUTED,t("请先用 velto-engine 打开 .velto 工程，连接将自动恢复。","Open a .velto file with velto-engine. This window will reconnect automatically."));
            });
            return None;
        };
        let online = self.offline.is_none();
        let mut out = None;
        let s = &self.state;
        let mut update = |cmd: Option<Value>| {
            if cmd.is_some() {
                out = cmd
            }
        };
        if !self.settings.open
            && ui.ctx().input(|i| i.key_pressed(Key::Space))
            && !ui.ctx().egui_wants_keyboard_input()
        {
            update(Some(json!({"op":if s.playing{"pause"}else{"play"}})));
        }
        let full = ui.available_width();
        let height = ui.available_height();
        let header = ui.cursor().min;
        ui.painter()
            .rect_filled(Rect::from_min_size(header, vec2(full, 62.)), 0, PANEL);
        ui.allocate_ui_with_layout(
            vec2(full, 62.),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.add_space(17.);
                ui.allocate_ui(vec2(full - 34., 60.), |ui| {
                    update(toolbar(ui, doc, s, online, &mut self.settings))
                });
            },
        );
        let warning = self
            .offline
            .as_ref()
            .or(doc.error.as_ref())
            .or(self.settings.error.as_ref())
            .or(s.audio_error.as_ref());
        let error = warning.is_some() || self.error;
        let foot = if let Some(w) = warning {
            w.to_string()
        } else if !self.notice.is_empty() {
            self.notice.clone()
        } else {
            let name = doc.file.rsplit(['\\', '/']).next().unwrap_or_default();
            format!(
                "{name}      /      {}      ·      ws://127.0.0.1:{port}/v1",
                t("自动重载", "Live reload")
            )
        };
        let bottom = match self.tab {
            Tab::Piano => 0.31,
            _ => 0.50,
        };
        let timeline_h = if doc.project.is_some() {
            (height * (1. - bottom) - 136.).max(158.)
        } else {
            0.
        };
        if let Some(p) = doc.project.as_ref() {
            update(arrangement::arrangement(
                ui,
                p,
                s,
                doc.revision,
                timeline_h,
                zh,
            ));
        }
        ui.painter().rect_filled(
            Rect::from_min_size(ui.cursor().min, vec2(full, 44.)),
            0,
            PANEL,
        );
        ui.allocate_ui_with_layout(
            vec2(full, 44.),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.add_space(13.);
                ui.spacing_mut().item_spacing.x = 7.;
                for (tab, name) in [
                    (Tab::Piano, t("钢琴卷帘", "Piano roll").to_string()),
                    (
                        Tab::Text,
                        if self.draft.dirty {
                            t("工程源码 *", "Source *")
                        } else {
                            t("工程源码", "Source")
                        }
                        .into(),
                    ),
                    (
                        Tab::Api,
                        format!("{}  ·  {}", t("操作", "Actions"), self.palette.tools.len()),
                    ),
                ] {
                    let selected = self.tab == tab;
                    let label = RichText::new(name)
                        .color(if selected { INK } else { MUTED })
                        .size(14.);
                    let resp = ui.add(Button::new(label).min_size(vec2(90., 29.)).frame(false));
                    if selected {
                        let r = resp.rect;
                        ui.painter()
                            .hline(r.x_range(), r.bottom() + 6., (2., LILAC));
                    }
                    if resp.clicked() {
                        self.tab = tab;
                    }
                }
                if let Some(t) = doc
                    .project
                    .as_ref()
                    .and_then(|p| p.tracks.iter().find(|t| Some(&t.id) == s.track.as_ref()))
                {
                    let c = t.clips.iter().find(|c| Some(&c.id) == s.clip.as_ref());
                    ui.add_space(14.);
                    ui.separator();
                    ui.colored_label(
                        Color32::from_rgb(t.color[0], t.color[1], t.color[2]),
                        &t.name,
                    );
                    if let Some(c) = c {
                        let info = if zh {
                            format!("{} 个音符      ·      第 {} 行", c.notes.len(), c.line)
                        } else {
                            format!("{} notes      ·      Line {}", c.notes.len(), c.line)
                        };
                        ui.add(
                            Label::new(
                                RichText::new(format!("/    {}      ·      {info}", c.id))
                                    .color(MUTED),
                            )
                            .truncate(),
                        );
                    }
                }
            },
        );
        let pane_h = (ui.available_height() - 30.).max(65.);
        ui.allocate_ui(vec2(full, pane_h), |ui| {
            ui.set_clip_rect(ui.max_rect());
            ui.set_min_size(vec2(full, pane_h));
            if self.tab == Tab::Piano {
                if let Some(p) = doc.project.as_ref() {
                    update(arrangement::piano(ui, p, s, pane_h, zh));
                } else {
                    ui.colored_label(
                        WARNING,
                        t(
                            "  无有效工程，请检查「工程源码」。",
                            "  No valid project. Check the Source tab.",
                        ),
                    );
                }
            } else {
                Frame::new().inner_margin(10).show(ui, |ui| {
                    ui.spacing_mut().item_spacing = vec2(9., 6.);
                    ui.spacing_mut().button_padding = vec2(10., 5.);
                    if self.tab == Tab::Text {
                        update(self.draft.draw(ui, doc, zh));
                    } else {
                        update(self.palette.draw(ui, doc, s, zh));
                    }
                });
            }
        });
        ui.painter().rect_filled(
            Rect::from_min_size(ui.cursor().min, vec2(full, 30.)),
            0,
            PANEL,
        );
        ui.allocate_ui_with_layout(
            vec2(full, 30.),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.add_space(15.);
                ui.add_sized(
                    [full - 235., 25.],
                    Label::new(RichText::new(&foot).size(12.).color(if error {
                        WARNING
                    } else {
                        MUTED
                    }))
                    .truncate(),
                )
                .on_hover_text(if error { &foot } else { &doc.file });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(14.);
                    ui.label(
                        RichText::new(format!("rev  {}", doc.revision))
                            .monospace()
                            .size(12.)
                            .color(MUTED),
                    );
                });
            },
        );
        update(self.settings.draw(ui.ctx()));
        out
    }
}
fn render(mut contexts: EguiContexts, mut studio: Local<Studio>, remote: Res<Remote>) -> Result {
    let ctx = contexts.ctx_mut()?;
    if !studio.initialized {
        style(ctx);
        studio.initialized = true;
    }
    studio.receive(&remote);
    let mut viewport = Ui::new(
        ctx.clone(),
        "viewport".into(),
        UiBuilder::new()
            .layer_id(LayerId::background())
            .max_rect(ctx.viewport_rect()),
    );
    let request = CentralPanel::default()
        .frame(Frame::new().fill(BG))
        .show(&mut viewport, |ui| studio.draw(ui, remote.port))
        .inner;
    if let Some(r) = request {
        if studio.offline.is_some() {
            studio.notice =
                labels(studio.settings.zh)("已离线，未提交", "Offline. Command not sent.").into();
            studio.error = true;
        } else if let Err(e) = remote.send(r) {
            studio.notice = e;
            studio.error = true;
        }
    }
    Ok(())
}
