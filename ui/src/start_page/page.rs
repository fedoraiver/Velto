use super::{
    handoff::{Action, Handoff},
    local::Local,
};
use crate::{icon, theme::State, tr, widgets::display_path};
use egui::{Button, CentralPanel, Frame, RichText, ScrollArea, Ui, vec2};
use std::path::Path;

struct Page {
    local: Local,
    handoff: Handoff,
    reveal_status: bool,
}

#[cfg(any(windows, target_os = "macos"))]
pub(crate) fn run() -> eframe::Result {
    let fonts = crate::theme::StartupFonts::start();
    let local = Local::load();
    // Leave the native draggable caption and window controls intact.
    let options = eframe::NativeOptions {
        viewport: icon::viewport()
            .with_title("Velto")
            .with_inner_size([640., 480.])
            .with_min_inner_size([380., 285.]),
        ..Default::default()
    };
    eframe::run_native(
        "Velto",
        options,
        Box::new(move |cc| {
            #[cfg(windows)]
            icon::install_taskbar_icon(cc);
            fonts.install(&cc.egui_ctx);
            local.theme.apply(&cc.egui_ctx);
            Ok(Box::new(Page {
                local,
                handoff: Handoff::default(),
                reveal_status: false,
            }))
        }),
    )
}

#[cfg(any(windows, target_os = "macos"))]
impl eframe::App for Page {
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let pending = matches!(self.handoff, Handoff::Pending(..));
        #[cfg(target_os = "macos")]
        let confirmed = super::finder::poll(&mut self.handoff, ui.ctx());
        #[cfg(windows)]
        let confirmed = self.handoff.poll();
        if confirmed {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        self.reveal_status |= pending && self.handoff.ready();
        if let Some(action) = self.draw(ui) {
            let t = |key: &str| tr(self.local.zh, key);
            self.handoff.choose(
                action,
                |create| {
                    let dialog = rfd::FileDialog::new()
                        .set_parent(frame)
                        .add_filter("Velto", &["veltopack"]);
                    if create {
                        dialog
                            .set_title(t("Choose a new project file"))
                            .set_file_name(format!("{}.veltopack", t("Untitled")))
                            .save_file()
                    } else {
                        dialog.set_title(t("Open project")).pick_file()
                    }
                },
                |choice| super::open::submit(choice, ui.ctx().clone()),
            );
            self.reveal_status = true;
            ui.ctx().request_repaint();
        }
        if matches!(self.handoff, Handoff::Pending(..)) {
            // Detect a disconnected worker even if it never signals completion.
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(250));
        }
    }
}

impl Page {
    fn draw(&mut self, ui: &mut Ui) -> Option<Action> {
        let t = |key: &str| tr(self.local.zh, key);
        let theme = &self.local.theme;
        let mut action = None;
        let reveal_status = std::mem::take(&mut self.reveal_status);
        CentralPanel::default()
            .frame(Frame::new().fill(theme.bg).inner_margin(20))
            .show(ui, |ui| {
                ScrollArea::vertical().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        icon::image(ui, 44.);
                        ui.heading(RichText::new("Velto").strong().size(theme.font + 14.));
                    });
                    ui.add_space(theme.padding * 2.);
                    ui.add_enabled_ui(self.handoff.ready(), |ui| {
                        let half = ((ui.available_width() - theme.padding) / 2.).floor();
                        let width = if half >= 140. {
                            half
                        } else {
                            ui.available_width()
                        };
                        ui.horizontal_wrapped(|ui| {
                            for (label, command) in
                                [("New project", Action::New), ("Open project", Action::Open)]
                            {
                                let button = Button::new(RichText::new(t(label)).strong())
                                    .min_size(vec2(width, theme.font + 30.))
                                    .wrap();
                                if ui.add(button).clicked() {
                                    action = Some(command);
                                }
                            }
                        });
                    });
                    if reveal_status {
                        ui.scroll_to_cursor(Some(egui::Align::Center));
                    }
                    match &self.handoff {
                        Handoff::Pending(choice, _) => {
                            ui.colored_label(
                                theme.accent,
                                t(if choice.create {
                                    "Creating project…"
                                } else {
                                    "Opening project…"
                                }),
                            );
                            ui.label(display_path(&choice.path.to_string_lossy()));
                        }
                        Handoff::Failed(choice, error) => {
                            ui.colored_label(
                                theme.color(State::Error),
                                t("Could not open the project."),
                            );
                            ui.label(display_path(&choice.path.to_string_lossy()));
                            ui.label(t(error));
                            if ui.button(t("Retry")).clicked() {
                                action = Some(Action::Retry);
                            }
                        }
                        _ => {}
                    }
                    ui.add_space(theme.padding * 2.);
                    ui.heading(t("Recent projects"));
                    ui.separator();
                    if self.local.recent.is_empty() {
                        ui.weak(t("No recent projects yet."));
                    }
                    ui.add_enabled_ui(self.handoff.ready(), |ui| {
                        for path in &self.local.recent {
                            let name = Path::new(path)
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy();
                            let button = Button::new(format!("{name}\n{}", display_path(path)))
                                .min_size(vec2(ui.available_width(), theme.font * 2. + 20.))
                                .wrap();
                            if ui.add(button).clicked() {
                                action = Some(Action::Existing(path.into()));
                            }
                        }
                    });
                });
            });
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, RawInput, Rect, Shape};

    #[test]
    fn ui_path_recent_button_shows_the_share_but_selects_the_original_package() {
        let ctx = Context::default();
        #[cfg(windows)]
        let (raw, label) = (
            r"\\?\UNC\studio\share\Sketch.veltopack",
            "Sketch.veltopack\n\\\\studio\\share\\Sketch.veltopack",
        );
        #[cfg(not(windows))]
        let (raw, label) = (
            "/Music/Live Set/Sketch.veltopack",
            "Sketch.veltopack\n/Music/Live Set/Sketch.veltopack",
        );
        let mut page = Page {
            local: Local {
                recent: vec![raw.into()],
                ..Default::default()
            },
            handoff: Handoff::Idle,
            reveal_status: false,
        };
        let mut frame = |events| {
            let mut selected = None;
            let mut out = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(640., 480.))),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    if let Some(action) = page.draw(ui) {
                        assert!(selected.replace(action).is_none());
                    }
                },
            );
            out.textures_delta.clear();
            (out, selected)
        };
        let (out, action) = frame(vec![]);
        assert_eq!(action, None);
        let pos = out
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == label => {
                    Some(t.pos + t.galley.rect.center().to_vec2())
                }
                _ => None,
            })
            .unwrap();
        let pointer = |pressed| {
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        };
        assert_eq!(frame(pointer(true)).1, None);
        assert_eq!(frame(pointer(false)).1, Some(Action::Existing(raw.into())));
        assert_eq!(page.local.recent[0], raw);
    }

    #[test]
    fn first_frame_offers_creation_open_and_recent_without_selecting_anything() {
        for zh in [false, true] {
            let ctx = Context::default();
            let mut page = Page {
                local: Local {
                    zh,
                    ..Local::default()
                },
                handoff: Handoff::Idle,
                reveal_status: false,
            };
            page.local.theme.apply(&ctx);
            let mut out = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(640., 480.))),
                    ..Default::default()
                },
                |ui| assert!(page.draw(ui).is_none()),
            );
            out.textures_delta.clear();
            for key in [
                "New project",
                "Open project",
                "Recent projects",
                "No recent projects yet.",
            ] {
                let label = tr(zh, key);
                assert!(
                    out.shapes
                        .iter()
                        .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == label)),
                    "{key}"
                );
            }
        }
    }
}
