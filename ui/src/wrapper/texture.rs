//! Composite the captured client in the wrapper's own egui layer. Input is
//! collected during layout, then checked against the complete layer stack.
#[cfg(windows)]
mod gpu;
#[cfg(windows)]
pub(crate) use gpu::install_gpu;

use egui::{
    Color32, Context, Event, Id, Key, LayerId, Modifiers, MouseWheelUnit, PointerButton, Pos2,
    Rect, Response, TextureHandle, TextureOptions, Ui, Vec2,
};
use std::{sync::Arc, time::Duration};
use velto_local::editor::{CAPACITY, Input, Mailbox};
use velto_protocol::editor_surface::{EditorStream, EditorSurface};

mod timeline;

#[derive(Default)]
pub(super) struct Client {
    timeline: timeline::Observation,
    live: Option<Live>,
    // Only a displayed image survives a size change. Its mailbox and gesture
    // always retire together, even when the new size soon changes back.
    image: Option<TextureHandle>,
    #[cfg(windows)]
    native: Option<gpu::Image>,
    #[cfg(windows)]
    cpu_only: bool,
    requested: Option<[u32; 2]>,
    pass: Option<Pass>,
}

struct Live {
    key: EditorStream,
    scale: f32,
    channel: Arc<Mailbox>,
    #[cfg(windows)]
    reader: Option<gpu::Reader>,
    #[cfg(windows)]
    gpu_frame: bool,
    #[cfg(windows)]
    restart_cpu: bool,
    bytes: Vec<u8>,
    sequence: u64,
    publication: u64,
    presented: bool,
    input: Gesture,
}

struct Pass {
    layer: LayerId,
    rect: Rect,
    id: Id,
    hover: bool,
    events: Vec<Event>,
    pointer: Option<Pos2>,
    modifiers: Modifiers,
    time: f64,
}

#[derive(Default)]
struct Gesture {
    buttons: u8,
    hover: bool,
    focused: bool,
    last: Option<(u16, Pos2, f64)>,
}

impl Live {
    fn create([width, height]: [u32; 2], scale: f32) -> Option<Self> {
        let (nonce, channel) = Mailbox::create([width, height])?;
        Some(Self {
            key: EditorStream {
                nonce,
                width,
                height,
            },
            scale,
            channel: Arc::new(channel),
            #[cfg(windows)]
            reader: None,
            #[cfg(windows)]
            gpu_frame: false,
            #[cfg(windows)]
            restart_cpu: false,
            bytes: vec![],
            sequence: 0,
            publication: 0,
            presented: false,
            input: Gesture::default(),
        })
    }

    fn has_frame(&self) -> bool {
        #[cfg(windows)]
        if self.restart_cpu || self.gpu_frame {
            return !self.restart_cpu;
        }
        self.sequence != 0
    }

    #[cfg(windows)]
    fn restart_on_cpu(&mut self) {
        self.channel.retire_texture();
        self.cancel();
        self.presented = false;
        self.restart_cpu = true;
        self.reader = None;
    }

    fn update(
        &mut self,
        ctx: &Context,
        texture: &mut Option<TextureHandle>,
        timing: &mut timeline::Observation,
        #[cfg(windows)] native: &mut Option<gpu::Image>,
    ) {
        #[cfg(windows)]
        if let Some(reader) = &mut self.reader {
            match reader.update(ctx, &self.channel, native, timing) {
                gpu::Update::Cpu => self.reader = None,
                gpu::Update::Idle => return,
                gpu::Update::Shown => {
                    *texture = None;
                    if !self.gpu_frame {
                        ctx.request_repaint();
                    }
                    self.gpu_frame = true;
                    self.publication += 1;
                    return;
                }
                gpu::Update::Restart => {
                    // A static editor might never produce another frame on
                    // this stream. Obtain a fresh CPU-only first frame.
                    self.restart_on_cpu();
                    *native = None;
                    ctx.request_repaint();
                    return;
                }
            }
        }
        let previous = if texture.is_some() { self.sequence } else { 0 };
        if let Some(update) = self.channel.read(previous, &mut self.bytes) {
            let submit = timing.submission(self.bytes.len());
            let colors = self
                .bytes
                .chunks_exact(4)
                .map(|p| Color32::from_rgb(p[2], p[1], p[0]))
                .collect();
            let image = egui::ColorImage::new(update.size, colors);
            if let Some(tex) = texture.as_mut().filter(|_| previous != 0) {
                if update.size == self.channel.size().map(|n| n as usize) {
                    tex.set(image, TextureOptions::LINEAR);
                } else {
                    tex.set_partial(update.origin, image, TextureOptions::LINEAR);
                }
            } else {
                *texture = Some(ctx.load_texture("Plug-in editor", image, TextureOptions::LINEAR));
                // Only a subsequent pass may collect events for this image.
                ctx.request_repaint();
            }
            #[cfg(windows)]
            {
                *native = None;
                self.gpu_frame = false;
            }
            self.sequence = update.sequence;
            self.publication += 1;
            if let Some(submit) = submit {
                submit.finish(true);
            }
        }
    }

    fn cancel(&mut self) {
        if self.input.focused || self.input.buttons != 0 || self.input.hover {
            self.channel.cancel();
        }
        self.input = Gesture::default();
    }
}

impl Client {
    pub(super) fn reset_input(&mut self) {
        // Leaving Native also revokes the old writer. Reopening the same
        // instance at the same size must wait for its own first frame.
        *self = Self::default();
    }

    pub(super) fn presented(&self, size: [u32; 2], scale: f32) -> bool {
        self.live.as_ref().is_some_and(|live| {
            live.presented && live.channel.size() == size && live.scale == scale
        })
    }

    pub(super) fn image_size(&self) -> Option<[u32; 2]> {
        #[cfg(windows)]
        if let Some(tex) = &self.native {
            return Some(tex.size);
        }
        self.image.as_ref().map(|tex| tex.size().map(|n| n as u32))
    }

    /// Only the destination rectangle changes during a preview. Keep the
    /// real client stream advancing. Without an input pass, finish cancels
    /// any gesture on that stream after layout is final.
    pub(super) fn preview(&mut self, ui: &mut Ui, rect: Rect, size: [u32; 2]) {
        self.draw(ui, rect, size, None);
    }

    pub(super) fn paint(&mut self, ui: &mut Ui, rect: Rect, r: &Response, size: [u32; 2]) {
        self.draw(ui, rect, size, Some(r));
    }

    fn draw(&mut self, ui: &mut Ui, rect: Rect, size: [u32; 2], response: Option<&Response>) {
        self.timeline.painted = false;
        self.pass = None;
        self.requested = None;
        if ui.is_sizing_pass() {
            return;
        }
        let visible = rect.is_finite() && rect.is_positive() && ui.is_rect_visible(rect);
        if response.is_some() && !visible {
            return;
        }
        let limit = ui.ctx().input(|i| i.max_texture_side);
        if size.iter().any(|&n| n as usize > limit) {
            return;
        }
        self.requested = Some(size);
        // Clipping a preview must not retire its real placement or mark an
        // unseen first frame as presented.
        if !visible {
            return;
        }
        let mut live = self
            .live
            .as_mut()
            .filter(|live| live.channel.size() == size);
        if let Some(live) = live.as_deref_mut() {
            live.update(
                ui.ctx(),
                &mut self.image,
                &mut self.timeline,
                #[cfg(windows)]
                &mut self.native,
            );
            self.timeline.painted = response.is_some() && live.has_frame();
        }
        ui.ctx().request_repaint_after(Duration::from_millis(16));
        let image = self
            .image
            .as_ref()
            .map(|tex| (tex.id(), tex.size().map(|n| n as u32)));
        #[cfg(windows)]
        let image = self.native.as_ref().map(|tex| (tex.id, tex.size)).or(image);
        if let Some((id, [w, h])) = image {
            // During a handoff the retained image can have a different
            // aspect ratio from both the preview and the requested stream.
            let retained = live.as_ref().is_none_or(|live| !live.has_frame());
            let destination = if response.is_none() || retained {
                let image = egui::vec2(w as f32, h as f32);
                Rect::from_center_size(rect.center(), image * (rect.size() / image).min_elem())
            } else {
                rect
            };
            ui.painter().image(
                id,
                destination,
                Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.)),
                Color32::WHITE,
            );
        } else {
            ui.put(
                Rect::from_center_size(rect.center(), Vec2::splat(18.)),
                egui::Spinner::new(),
            );
        }
        // Events in the first upload pass were aimed at the previous image.
        let (Some(r), Some(live)) = (response, live.filter(|live| live.presented)) else {
            return;
        };
        let hover = r.contains_pointer();
        let held = live.input.buttons != 0;
        if hover && ui.input(|i| i.pointer.any_pressed()) {
            r.request_focus();
        }
        let focus = r.has_focus();
        let mut events = Vec::new();
        let mut budget = CAPACITY;
        let mut overflow = false;
        let mut collect = |event: &Event| {
            let count = match event {
                Event::Text(s) => s.encode_utf16().take(CAPACITY + 1).count(),
                Event::MouseWheel { delta, .. } if delta.x != 0. && delta.y != 0. => 2,
                _ => 1,
            };
            if count > budget {
                overflow = true;
                return;
            }
            budget -= count;
            events.push(event.clone());
        };
        let (pointer, modifiers, time) = ui.input_mut(|input| {
            let mut wheel = false;
            input.events.retain(|event| {
                let consume = match event {
                    Event::PointerMoved(_) | Event::PointerButton { .. } | Event::PointerGone => {
                        if hover || held || live.input.hover {
                            collect(event);
                        }
                        return true;
                    }
                    Event::MouseWheel { .. } if hover => {
                        wheel = true;
                        true
                    }
                    Event::ModifiersChanged(_) if focus => {
                        collect(event);
                        return true;
                    }
                    Event::Text(_) | Event::Key { .. }
                        if focus && (live.input.focused || hover) =>
                    {
                        true
                    }
                    _ => false,
                };
                if consume {
                    collect(event);
                }
                !consume
            });
            if wheel {
                input.smooth_scroll_delta = Vec2::ZERO;
            }
            (input.pointer.interact_pos(), input.modifiers, input.time)
        });
        if overflow {
            return;
        }
        self.pass = Some(Pass {
            layer: r.layer_id,
            rect,
            id: r.id,
            hover,
            events,
            pointer,
            modifiers,
            time,
        });
    }

    pub(super) fn prepare(&mut self, surface: Option<&EditorSurface>, active: bool) {
        let Some(surface) = surface.filter(|_| active) else {
            let pending =
                (active && self.live.is_none()).then(|| std::mem::take(&mut self.timeline));
            self.reset_input();
            if let Some(pending) = pending {
                self.timeline = pending;
            }
            return;
        };
        if !surface.visible {
            // A painted modal backdrop can keep the last image, never its input.
            self.timeline.retire();
            self.live = None;
            self.pass = None;
            if self.requested.take().is_none() {
                self.image = None;
                #[cfg(windows)]
                {
                    self.native = None;
                }
            }
        } else if self.live.as_ref().is_none_or(|live| {
            #[cfg(windows)]
            if live.restart_cpu {
                return true;
            }
            self.requested != Some(live.channel.size()) || live.scale != surface.scale
        }) {
            #[cfg(windows)]
            {
                self.cpu_only |= self.live.as_ref().is_some_and(|live| live.restart_cpu);
            }
            // A zoom can change the content before new metrics arrive.
            self.timeline.retire();
            self.live = None;
            self.pass = None;
        }
    }

    #[cfg(test)]
    fn finish(&mut self, ctx: &Context, surface: Option<&mut EditorSurface>, active: bool) -> bool {
        self.prepare(surface.as_deref(), active);
        !active || self.finish_prepared(ctx, surface)
    }

    /// Only the final pass can enqueue input. All views have released obsolete
    /// mailboxes before any visible view tries to allocate a new one.
    pub(super) fn finish_prepared(
        &mut self,
        ctx: &Context,
        surface: Option<&mut EditorSurface>,
    ) -> bool {
        let Some(surface) = surface else {
            return true;
        };
        surface.stream = None;
        if !surface.visible {
            return true;
        }
        let Some(size) = self.requested.take() else {
            return false;
        };
        let pass = self.pass.take();
        if self.live.is_none() {
            self.live = Live::create(size, surface.scale);
            self.timeline.stream(self.live.is_some(), size);
            #[cfg(windows)]
            if !self.cpu_only
                && let Some(live) = &mut self.live
            {
                live.reader = gpu::Reader::offer(ctx, live.key.nonce, &live.channel);
            }
        }
        let Some(live) = &mut self.live else {
            return false;
        };
        surface.stream = Some(live.key);
        live.presented = live.has_frame();
        let Some(pass) = pass else {
            live.cancel();
            return true;
        };
        let focus = ctx.memory(|m| m.has_focus(pass.id));
        if !ctx.input(|i| i.focused)
            || (live.input.focused && !focus)
            || ctx.dragged_id().is_some_and(|id| id != pass.id)
            || egui::DragAndDrop::has_any_payload(ctx)
        {
            live.cancel();
            return true;
        }
        let transform = ctx
            .layer_transform_to_global(pass.layer)
            .unwrap_or_default();
        let full = transform * pass.rect;
        let scale = ctx.pixels_per_point();
        let pixel = |pos| super::geometry::pixel_position(pos, scale);
        let image = Rect::from_min_max(pixel(full.min), pixel(full.max));
        let inside = |pos: Pos2| {
            let p = pixel(pos);
            (image.left()..image.right()).contains(&p.x)
                && (image.top()..image.bottom()).contains(&p.y)
                && ctx.layer_id_at(pos) == Some(pass.layer)
                && p.x >= surface.x as f32
                && p.y >= surface.y as f32
                && p.x < (surface.x + surface.width as i32) as f32
                && p.y < (surface.y + surface.height as i32) as f32
                && !surface.occlusions.as_slice().iter().any(|o| {
                    p.x >= o.left as f32
                        && p.x < o.right as f32
                        && p.y >= o.top as f32
                        && p.y < o.bottom as f32
                })
        };
        let hovered = pass.hover && pass.pointer.is_some_and(inside);
        // Only a final pass over the actual, unoccluded client can
        // establish readiness. The first upload never collects a Pass.
        if hovered {
            self.timeline.frame(live.publication);
        }
        let input = &mut live.input;
        let mut accepted = false;
        let mut send = |kind: u8, code: u16, mods: Modifiers, pos: Pos2| {
            let Some([x, y]) = coordinates(image, pixel(pos), live.channel.size()) else {
                return false;
            };
            let sent = live.channel.send(Input {
                kind,
                code,
                modifiers: mod_bits(mods),
                x,
                y,
            });
            accepted |= sent && self.timeline.wants_input(kind);
            sent
        };
        let mut ok = true;
        for event in pass.events {
            match event {
                Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers,
                } => {
                    let button = match button {
                        PointerButton::Primary => 0,
                        PointerButton::Secondary => 1,
                        PointerButton::Middle => 2,
                        _ => continue,
                    };
                    let bit = 1 << button;
                    if pressed {
                        if !pass.hover || !inside(pos) || input.buttons & bit != 0 {
                            continue;
                        }
                        let double = input.last.is_some_and(|(b, p, t)| {
                            b == button
                                && pass.time - t
                                    < ctx.options(|o| o.input_options.max_double_click_delay)
                                && p.distance(pos) < ctx.options(|o| o.input_options.max_click_dist)
                        });
                        input.last = (!double).then_some((button, pos, pass.time));
                        input.buttons |= bit;
                        input.focused = focus;
                        ok = send(
                            if double { Input::DOUBLE } else { Input::DOWN },
                            button,
                            modifiers,
                            pos,
                        );
                    } else if input.buttons & bit != 0 {
                        input.buttons &= !bit;
                        ok = send(Input::UP, button, modifiers, pos);
                    }
                }
                Event::PointerMoved(pos) if input.buttons != 0 || (hovered && inside(pos)) => {
                    input.hover = true;
                    ok = send(Input::MOVE, 0, pass.modifiers, pos);
                }
                Event::PointerGone if input.buttons != 0 => {
                    ok = false;
                }
                Event::MouseWheel {
                    unit,
                    delta,
                    modifiers,
                    ..
                } if hovered => {
                    let factor = match unit {
                        MouseWheelUnit::Point => 3.,
                        MouseWheelUnit::Line => 120.,
                        MouseWheelUnit::Page => 360.,
                    };
                    for (kind, d) in [(Input::WHEEL, delta.y), (Input::HORIZONTAL, delta.x)] {
                        let ticks = (d * factor).round() as i16;
                        if ticks != 0 {
                            ok &= send(kind, ticks as u16, modifiers, pass.pointer.unwrap());
                        }
                    }
                }
                Event::ModifiersChanged(m) if focus && input.focused => {
                    ok = send(Input::MODIFIERS, 0, m, full.min);
                }
                Event::Key {
                    key,
                    pressed,
                    modifiers,
                    ..
                } if focus && input.focused => {
                    if let Some(vk) = virtual_key(key) {
                        ok = send(
                            if pressed {
                                Input::KEY_DOWN
                            } else {
                                Input::KEY_UP
                            },
                            vk,
                            modifiers,
                            full.min,
                        );
                    }
                }
                Event::Text(text) if focus && input.focused => {
                    for ch in text.encode_utf16() {
                        if !send(Input::CHAR, ch, pass.modifiers, full.min) {
                            ok = false;
                            break;
                        }
                    }
                }
                _ => {}
            }
            if !ok {
                break;
            }
        }
        if input.hover && !hovered && input.buttons == 0 {
            input.hover = false;
            ok &= send(Input::LEAVE, 0, pass.modifiers, full.min);
        }
        if !ok {
            live.cancel();
        } else if accepted {
            // Ignore pending pixels published before the batch was accepted.
            self.timeline.accept(live.publication);
        }
        true
    }
}

fn coordinates(rect: Rect, pos: Pos2, size: [u32; 2]) -> Option<[i16; 2]> {
    if !rect.is_finite() || !rect.is_positive() || !pos.is_finite() {
        return None;
    }
    // Divide last so integer pixel boundaries survive the round trip, even
    // when a layer transform also scales the image.
    let axis = |p: f32, min: f32, extent: f32, pixels: u32| {
        (f64::from(p - min) * f64::from(pixels) / f64::from(extent)).floor() as i16
    };
    Some([
        axis(pos.x, rect.min.x, rect.width(), size[0]),
        axis(pos.y, rect.min.y, rect.height(), size[1]),
    ])
}

fn mod_bits(m: Modifiers) -> u8 {
    let flags = u8::from(m.shift) * Input::SHIFT
        | u8::from(m.ctrl) * Input::CTRL
        | u8::from(m.alt) * Input::ALT;
    #[cfg(target_os = "macos")]
    let flags = flags | u8::from(m.mac_cmd) * Input::COMMAND;
    flags
}

fn virtual_key(key: Key) -> Option<u16> {
    Some(match key {
        Key::Escape => 27,
        Key::Comma => 188,
        Key::Period => 190,
        Key::Minus => 189,
        Key::Equals | Key::Plus => 187,
        Key::Semicolon => 186,
        Key::Slash => 191,
        Key::Backtick => 192,
        Key::OpenBracket => 219,
        Key::Backslash => 220,
        Key::CloseBracket => 221,
        Key::Quote => 222,
        _ => crate::plugins::editor_keys::virtual_key(&key.name().to_ascii_lowercase())? as u16,
    })
}

#[cfg(test)]
mod lifetimes;
#[cfg(test)]
mod tests;
