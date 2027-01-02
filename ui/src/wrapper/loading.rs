//! Transient, desktop-local feedback. No provisional rectangle or placement
//! ticket is a saved Wrapper layout key.
use super::{
    Context, Document, Id, Mode, Rect, Ui, UiBuilder, Value, Wrapper, native, plugins, tr,
};
use crate::Desktop;
use egui::{Align, Area, Label, Layout, Order, PointerButton, Pos2, Sense, Vec2, vec2};
use velto_protocol::plugins::{PluginDevice, PluginFormat};

const SIZE: Vec2 = Vec2::new(320., 140.);

pub(crate) fn measured(view: &Value) -> bool {
    view["placement_pending"] == false && native::metrics(view).is_some()
}

impl Wrapper {
    pub(crate) fn focus_existing(
        &mut self,
        doc: &Document,
        manager: &plugins::Manager,
        id: &str,
    ) -> bool {
        let Some(view) = self.views.get(id) else {
            return false;
        };
        if view.dismissing() {
            return true;
        }
        let Some((group, row)) = manager.wrapper_host(doc.revision, id) else {
            return false;
        };
        if group["generation"] != view.generation {
            return false;
        }
        if view.open && row["editor_open"] == true {
            self.focus(id, view.generation, doc.revision);
            true
        } else if row["editor_supported"] == false {
            self.frames.open(id, &view.title);
            true
        } else {
            false
        }
    }

    pub(crate) fn finish_loading(
        &mut self,
        instance: &str,
        generation: u64,
        row: &Value,
        window: &Window,
        external: bool,
    ) -> bool {
        if external {
            self.open(instance, generation, true);
            if let Some(view) = self.views.get_mut(instance) {
                view.set_mode(Mode::External);
            }
            return true;
        }
        let (Some(origin), Some(metrics)) = (window.rect, native::metrics(row)) else {
            return false;
        };
        self.open(instance, generation, true);
        let Some(view) = self
            .views
            .get_mut(instance)
            .filter(|v| v.generation == generation && !v.dismissing())
        else {
            return false;
        };
        view.set_mode(Mode::Native);
        // The first sizing pass can be hidden. Give the visible placement
        // priority over the periodic full device and preset page.
        self.next = Some(std::time::Instant::now() + super::HANDOFF_PRIORITY);
        self.frames
            .open_from(instance, &window.title, origin, metrics);
        true
    }
}

#[derive(Debug, PartialEq, Eq, Hash)]
pub(crate) enum Action {
    Close,
    Retry,
    Restart(u64),
}

pub(crate) enum Status<'a> {
    Working(&'static str),
    Rejected(&'a str),
    Unconfirmed,
    Failed(&'a str),
    Recovery {
        detail: &'a str,
        guidance: &'static str,
        action: Option<Action>,
    },
}

pub(crate) struct Window {
    pub(crate) ticket: u64,
    pub(crate) rect: Option<Rect>,
    drag_start: Option<Pos2>,
    pub(crate) folded: bool,
    title: String,
    name: Option<String>,
    track: Option<String>,
}

impl Window {
    pub(crate) fn new(ticket: u64) -> Self {
        Self {
            ticket,
            rect: None,
            drag_start: None,
            folded: false,
            title: String::new(),
            name: None,
            track: None,
        }
    }

    fn id(&self) -> Id {
        Id::new(("wrapper-loading", self.ticket))
    }

    pub(crate) fn remember_track(&mut self, doc: &Document, request: &Value) {
        if self.track.is_none()
            && let Some(project) = &doc.project
        {
            self.track = project
                .tracks
                .iter()
                .find(|t| {
                    request["track"] == t.id
                        || t.inserts.iter().any(|s| {
                            s.device
                                .as_ref()
                                .is_some_and(|d| request["instance"] == d.instance_id)
                        })
                })
                .map(|t| t.name.clone());
        }
    }

    pub(crate) fn interacting(&self, ctx: &Context) -> bool {
        self.folded
            || self.drag_start.is_some()
            || ctx.input(|i| {
                (i.pointer.any_down() || i.pointer.any_released())
                    && i.pointer
                        .interact_pos()
                        .is_some_and(|p| self.rect.is_some_and(|r| r.contains(p)))
            })
    }

    fn position(&mut self, ctx: &Context, work: Rect, dock: Option<Rect>, index: usize) -> Rect {
        let bounds = dock.unwrap_or(work);
        let size = SIZE.min(bounds.size());
        let initial = bounds.center() + Vec2::splat(24. * (index % 8) as f32) - size * 0.5;
        let mut pos = self
            .rect
            .filter(|_| dock.is_none())
            .map_or(initial, |r| r.min);
        if dock.is_none()
            && !ctx.input(crate::widgets::pointer_cancelled)
            && let Some(handle) = ctx.read_response(self.id().with("title"))
            && handle.dragged_by(PointerButton::Primary)
            && let Some(delta) = handle.total_drag_delta()
        {
            pos = *self.drag_start.get_or_insert(pos) + delta;
            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        } else {
            self.drag_start = None;
        }
        Rect::from_min_size(pos.max(bounds.min).min(bounds.max - size), size)
    }
}

pub(crate) struct Feedback<'a> {
    ctx: &'a Context,
    work: Rect,
    doc: &'a Document,
    desktop: &'a Desktop,
    zh: bool,
    index: usize,
}

impl<'a> Feedback<'a> {
    pub(crate) fn new(
        ctx: &'a Context,
        work: Rect,
        doc: &'a Document,
        desktop: &'a Desktop,
        zh: bool,
    ) -> Self {
        Self {
            ctx,
            work,
            doc,
            desktop,
            zh,
            index: 0,
        }
    }

    pub(crate) fn placement(
        &mut self,
        window: &mut Window,
        request: &Value,
        status: Status<'_>,
    ) -> Option<Action> {
        let format = request["format"]
            .as_str()
            .and_then(PluginFormat::from_key)
            .unwrap_or_default();
        let class = request["class_id"].as_str().unwrap_or_default();
        window.remember_track(self.doc, request);
        self.title(window, format, class, request["fingerprint"].as_str());
        self.show(window, None, status)
    }

    pub(crate) fn device(
        &mut self,
        window: &mut Window,
        device: &PluginDevice,
        status: Status<'_>,
    ) -> Option<Action> {
        if window.track.is_none() {
            window.track = self
                .doc
                .project
                .as_ref()?
                .plugin_devices()
                .find(|(_, _, _, d)| d.instance_id == device.instance_id)
                .map(|(track, _, _, _)| track.name.clone());
        }
        self.title(
            window,
            device.format,
            &device.class_id,
            device.fingerprint.as_deref(),
        );
        let dock = self
            .desktop
            .wrapper_layout
            .loading_dock(&device.instance_id, self.work);
        self.show(window, dock, status)
    }

    fn title(
        &self,
        window: &mut Window,
        format: PluginFormat,
        class: &str,
        fingerprint: Option<&str>,
    ) {
        if window.name.is_some() && window.track.is_some() && !window.title.is_empty() {
            return;
        }
        if window.name.is_none() {
            window.name = plugins::placement::catalog(self.ctx)
                .modules
                .iter()
                .filter(|m| {
                    m.format == format
                        && m.fingerprint.as_deref() == fingerprint
                        && m.error.is_none()
                })
                .flat_map(|m| &m.classes)
                .find(|c| c.cid == class && !c.name.is_empty())
                .map(|c| c.name.clone());
        }
        let name = window.name.as_deref().unwrap_or(class);
        if let Some(track) = &window.track {
            window.title = format!("{name} · {track}");
        } else if window.title.is_empty() {
            window.title = name.to_owned();
        }
    }

    fn show(
        &mut self,
        window: &mut Window,
        dock: Option<Rect>,
        status: Status<'_>,
    ) -> Option<Action> {
        let ctx = self.ctx;
        let mut rect = window.position(ctx, self.work, dock, self.index);
        let style = ctx.global_style();
        let openness = ctx.animate_bool_with_time(
            window.id().with("body"),
            !window.folded,
            style.animation_time,
        );
        let side = style.spacing.interact_size.y.max(24.);
        let height = side + 16.;
        if openness < 1. {
            // Five points of frame and four of button inset on either side.
            let compact = crate::widgets::compact_title_width(
                ctx,
                &window.title,
                side,
                style.spacing.item_spacing.x,
            ) + 18.;
            rect.set_width(egui::lerp(
                compact.min(rect.width())..=rect.width(),
                openness,
            ));
        }
        rect.set_height(egui::lerp(
            height.min(rect.height())..=rect.height(),
            openness,
        ));
        self.index += 1;
        let id = window.id();
        let result = Area::new(id)
            .order(Order::Middle)
            .fade_in(false)
            .constrain(false)
            .fixed_pos(rect.min)
            .default_size(rect.size())
            .show(ctx, |ui| {
                if ui.is_sizing_pass() {
                    ctx.request_discard("Measure the plug-in loading window");
                }
                ui.set_min_size(rect.size());
                ui.shrink_clip_rect(rect);
                let frame = egui::Frame::window(ui.style());
                ui.painter().rect(
                    rect,
                    frame.corner_radius,
                    frame.fill,
                    frame.stroke,
                    egui::StrokeKind::Inside,
                );
                let mut header = rect.shrink(5.);
                header.max.y =
                    (header.min.y + ui.spacing().interact_size.y.max(24.) + 6.).min(header.max.y);
                crate::widgets::paint_title_bar(ui, header, frame.inner_margin(4), openness == 0.);
                let mut bar = ui.new_child(
                    UiBuilder::new()
                        .max_rect(header.shrink2(vec2(4., 0.)))
                        .layout(Layout::right_to_left(Align::Center)),
                );
                let side = bar
                    .spacing()
                    .interact_size
                    .y
                    .max(24.)
                    .min(bar.available_width() / 3.);
                let slot = Rect::from_min_size(
                    bar.max_rect().right_top() + vec2(-side, 3.),
                    vec2(side, (bar.max_rect().height() - 6.).max(1.)),
                );
                if crate::widgets::close_button_at(&mut bar, slot)
                    .on_hover_text(tr(self.zh, "Cancel opening this window"))
                    .clicked()
                {
                    return Some(Action::Close);
                }
                let mut title = bar.available_rect_before_wrap();
                let fold = Rect::from_min_size(title.left_top() + vec2(0., 3.), slot.size());
                let was_folded = window.folded;
                crate::widgets::fold_button(ui, id.with("fold"), fold, &mut window.folded);
                if was_folded != window.folded {
                    ctx.request_repaint();
                }
                title.min.x = fold.right();
                crate::widgets::title_label(ui, title, &window.title);
                let handle = ui
                    .interact(
                        title,
                        id.with("title"),
                        if dock.is_some() {
                            Sense::hover()
                        } else {
                            Sense::drag()
                        },
                    )
                    .on_hover_text(&window.title);
                if dock.is_none() {
                    handle.on_hover_cursor(egui::CursorIcon::Grab);
                }
                if window.folded || openness < 1. {
                    return None;
                }
                let mut body = rect.shrink(12.);
                body.min.y = header.bottom() + 6.;
                let mut content = ui.new_child(
                    UiBuilder::new()
                        .max_rect(body)
                        .layout(Layout::top_down(Align::Center)),
                );
                content.shrink_clip_rect(body);
                self.body(&mut content, status)
            });
        window.rect = Some(result.response.rect);
        if dock.is_none() && result.inner != Some(Action::Close) {
            crate::floating::Target::Loading(window.ticket).visible(ctx, result.response.layer_id);
        }
        result.inner
    }

    fn body(&self, ui: &mut Ui, status: Status<'_>) -> Option<Action> {
        let t = |text: &str| tr(self.zh, text);
        let (message, detail, retry) = match status {
            Status::Working(stage) => {
                ui.add_space(10.);
                if self.desktop.theme.interface_animations {
                    ui.spinner();
                } else {
                    ui.ctx().request_repaint_after(crate::plugin_launch::POLL);
                }
                ui.add_space(3.);
                ui.label(t(stage));
                return None;
            }
            Status::Rejected(reason) => ("Could not place the plug-in.", reason, "Retry placement"),
            Status::Failed(reason) => ("Could not open the plug-in.", reason, "Retry"),
            Status::Recovery {
                detail,
                guidance,
                action,
            } => {
                ui.add(Label::new(detail).truncate()).on_hover_text(detail);
                ui.colored_label(ui.visuals().warn_fg_color, t(guidance));
                let action = action?;
                let label = match action {
                    Action::Restart(_) => "Restart plug-in…",
                    Action::Retry => "Check status",
                    Action::Close => return None,
                };
                // A press on Retry cannot release on a new restart decision.
                return ui
                    .push_id(&action, |ui| ui.button(t(label)).clicked())
                    .inner
                    .then_some(action);
            }
            Status::Unconfirmed => (
                "Placement has not been confirmed.",
                "",
                "Check before retrying",
            ),
        };
        ui.colored_label(ui.visuals().warn_fg_color, t(message));
        if !detail.is_empty() {
            ui.add(Label::new(detail).truncate()).on_hover_text(detail);
        }
        ui.button(t(retry)).clicked().then_some(Action::Retry)
    }
}
