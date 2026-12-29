//! Native placement belongs to the window manager between layout restores.
use crate::layout::{Detached, Panel};
use egui::{Context, InputState, Pos2, Vec2, ViewportBuilder, ViewportCommand};
use std::collections::{HashMap, hash_map::Entry};

#[cfg(windows)]
mod native;
#[cfg(not(windows))]
pub(crate) use eframe::run_native;
#[cfg(windows)]
pub(crate) use native::run_native;

#[cfg(windows)]
mod placement;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq)]
struct Geometry {
    pos: Option<Pos2>,
    position_scale: Option<f32>,
    size: Vec2,
}

impl Geometry {
    fn saved(window: &Detached) -> Self {
        Self {
            pos: window.pos,
            position_scale: window.position_scale,
            size: window.size,
        }
    }

    fn read(input: &InputState, previous: Self) -> Option<Self> {
        let info = input.viewport();
        if info.minimized == Some(true)
            || info.maximized == Some(true)
            || info.fullscreen == Some(true)
            || info.close_requested()
        {
            return None;
        }
        // Wayland may expose only the client area, with no desktop coordinates.
        let inner = info.inner_rect.or(input.raw.screen_rect)?;
        let scale = input.pixels_per_point();
        let size = (inner.size() * scale).round() / scale;
        if !size.is_finite() || size.x <= 0. || size.y <= 0. {
            return None;
        }
        // Both rectangles are already in this viewport's egui points. Never
        // substitute the client origin (below the title bar) for the frame.
        let outer_pos = info
            .outer_rect
            .filter(|r| r.is_finite() && r.is_positive())
            .map(|r| r.min);
        Some(Self {
            pos: outer_pos.or(previous.pos),
            position_scale: if outer_pos.is_some() {
                cfg!(windows).then_some(scale)
            } else {
                previous.position_scale
            },
            size,
        })
    }

    fn write(self, window: &mut Detached) {
        window.pos = self.pos;
        window.position_scale = self.position_scale;
        window.size = self.size;
    }
}

struct Live {
    saved: Option<Geometry>,
    pending: Option<(Geometry, f64)>,
    #[cfg(windows)]
    place: bool,
}

#[derive(Default)]
pub struct Windows(HashMap<Panel, Live>);

impl Windows {
    pub fn retain(&mut self, windows: &[Detached]) {
        self.0.retain(|p, _| windows.iter().any(|w| w.panel == *p));
    }

    pub fn restore_layout(&mut self) {
        // A layout may be reselected while its last move is still pending.
        for live in self.0.values_mut() {
            live.saved = None;
            live.pending = None;
            #[cfg(windows)]
            {
                live.place = true;
            }
        }
    }

    pub fn snapshot(&self, windows: &mut [Detached]) {
        for window in windows {
            if let Some((geometry, _)) = self.0.get(&window.panel).and_then(|w| w.pending) {
                geometry.write(window);
            }
        }
    }

    pub fn prepare(
        &mut self,
        ctx: &Context,
        window: &Detached,
        mut builder: ViewportBuilder,
    ) -> ViewportBuilder {
        if ctx.embed_viewports() {
            return builder;
        }
        let saved = Geometry::saved(window);
        match self.0.entry(window.panel) {
            Entry::Vacant(entry) => {
                entry.insert(Live {
                    saved: Some(saved),
                    pending: None,
                    #[cfg(windows)]
                    place: window.pos.is_some(),
                });
                builder = builder.with_inner_size(window.size);
                if !cfg!(windows)
                    && let Some(pos) = window.pos
                {
                    builder = builder.with_position(pos);
                }
            }
            Entry::Occupied(mut entry) => {
                let live = entry.get_mut();
                if live.saved != Some(saved) {
                    #[cfg(not(windows))]
                    {
                        // egui caches the original builder, even after native moves.
                        // An explicit restore to that same location still needs a command.
                        let id = window.panel.viewport();
                        if let Some(pos) = window.pos {
                            ctx.send_viewport_cmd_to(id, ViewportCommand::OuterPosition(pos));
                        }
                        ctx.send_viewport_cmd_to(id, ViewportCommand::InnerSize(window.size));
                    }
                    live.saved = Some(saved);
                    live.pending = None;
                }
            }
        }
        builder
    }

    pub fn update(&mut self, window: &mut Detached, ctx: &Context) {
        #[cfg(windows)]
        if self.place(window, ctx, placement::monitors) {
            return;
        }
        ctx.input(|input| self.observe(window, input));
    }

    #[cfg(windows)]
    fn place(
        &mut self,
        window: &Detached,
        ctx: &Context,
        monitors: impl FnOnce() -> Vec<placement::Monitor>,
    ) -> bool {
        let Some(live) = self.0.get_mut(&window.panel) else {
            return false;
        };
        if !std::mem::take(&mut live.place) {
            return false;
        }
        // Resize at the window's current DPI. Winit preserves the logical
        // client size if the following move crosses a DPI boundary.
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(window.size));
        if let Some(pos) = window.pos {
            let scale = ctx.input(InputState::pixels_per_point);
            let pos = placement::position(
                pos,
                window.position_scale,
                window.size,
                scale,
                ctx.zoom_factor(),
                &monitors(),
            );
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos));
        }
        // This input still describes the frame before the placement commands.
        true
    }

    fn observe(&mut self, window: &mut Detached, input: &InputState) {
        // Native title-bar drags do not reliably produce egui pointer events.
        const SETTLE_SECONDS: f64 = 0.2;
        let Some(live) = self.0.get_mut(&window.panel) else {
            return;
        };
        let saved = Geometry::saved(window);
        let Some(next) = Geometry::read(input, saved).filter(|g| *g != saved) else {
            live.pending = None;
            return;
        };
        match live.pending {
            Some((last, since)) if last == next => {
                if input.time - since >= SETTLE_SECONDS {
                    next.write(window);
                    live.saved = Some(next);
                    live.pending = None;
                }
            }
            _ => live.pending = Some((next, input.time)),
        }
    }
}
