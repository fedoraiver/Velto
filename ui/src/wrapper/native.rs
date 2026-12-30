//! The vendor's client and the Wrapper viewport have independent sizes.
use super::{
    frame::NativeFit,
    geometry::{Geometry, pixel_position},
};
use egui::{ScrollArea, Sense, Ui, scroll_area};
use serde::Deserialize;
use serde_json::Value;
use velto_protocol::editor_surface::{EditorMetrics, ScaleStatus};

pub(super) fn metrics(row: &Value) -> Option<EditorMetrics> {
    if row["editor_open"] != true {
        return None;
    }
    EditorMetrics::deserialize(&row["editor_metrics"])
        .ok()
        .filter(EditorMetrics::is_valid)
}

pub(super) fn hint(metrics: Option<EditorMetrics>, scale: f32) -> Option<&'static str> {
    let m = metrics.filter(|m| m.scale == scale)?;
    match m.scale_status {
        ScaleStatus::Unsupported if scale != 1. => {
            Some("This editor does not support the selected zoom. Scroll if needed.")
        }
        ScaleStatus::Error => Some("The editor could not apply this zoom. Scroll if needed."),
        _ => None,
    }
}

pub(super) fn show(
    ui: &mut Ui,
    geometry: &mut Geometry,
    id: &str,
    scale: f32,
    fit: NativeFit,
    mut paint: impl FnMut(&mut Ui, egui::Rect, &egui::Response),
) {
    let available = ui.available_rect_before_wrap();
    if !available.is_positive() {
        return;
    }
    let size = fit.client();
    let widget = ui.make_persistent_id(("native-client", id));
    let mut register = |ui: &mut Ui| {
        let (_, slot) = ui.allocate_space(size);
        // The frame reserves room for rounding. Snap the origin just once and
        // keep the full client pixel count for both the texture and its hits.
        let pixels = ui.ctx().pixels_per_point();
        let origin = pixel_position(slot.min, pixels).to_vec2().ceil();
        let end = origin + (size * pixels).round();
        let point = |v: egui::Vec2| egui::pos2(v.x / pixels, v.y / pixels);
        let rect = egui::Rect::from_min_max(point(origin), point(end));
        let response = ui.interact(rect, widget, Sense::click_and_drag());
        paint(ui, rect, &response);
        geometry.register(ui, id, rect, scale);
    };
    if size.x <= available.width() && size.y <= available.height() {
        register(ui);
    } else {
        // Drags on the image belong to the editor. Reserve the bars for scrolling.
        ui.spacing_mut().scroll.floating = false;
        let mut scroll = scroll_area::ScrollSource::default();
        scroll.drag = scroll_area::DragScroll::Never;
        ScrollArea::both()
            .id_salt(("native-editor", id))
            .scroll_source(scroll)
            .content_margin(0.)
            .min_scrolled_width(0.)
            .min_scrolled_height(0.)
            .auto_shrink(false)
            .show_viewport(ui, |ui, viewport| {
                ui.shrink_clip_rect(viewport.translate(ui.max_rect().min.to_vec2()));
                register(ui);
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Pos2, RawInput, Rect, ViewportId, vec2};

    #[test]
    fn oversized_native_client_leaves_scrollbars_outside_the_popup() {
        let ctx = Context::default();
        let mut geometry = Geometry::default();
        let mut last = None;
        for frame in 0..5 {
            let mut input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400., 300.))),
                ..Default::default()
            };
            input
                .viewports
                .get_mut(&ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(1.5);
            ctx.run_ui(input, |ui| {
                geometry.begin();
                ui.style_mut().animation_time = 0.;
                let id = ui.make_persistent_id(egui::IdSalt::new(("native-editor", "fx")));
                if frame == 3 {
                    let mut state = egui::scroll_area::State::load(&ctx, id).unwrap();
                    state.offset = vec2(100., 50.);
                    state.store(&ctx, id);
                }
                let m = EditorMetrics {
                    width: 1252,
                    height: 730,
                    dpi: 144,
                    scale: 1.25,
                    scale_status: ScaleStatus::Unsupported,
                };
                let fit = NativeFit::measure(ui, m, 1.25);
                show(ui, &mut geometry, "fx", 1.25, fit, |_, _, _| {});
                last = geometry.finish(&ctx).remove("fx");
            })
            .drop_without_applying_deltas();
        }
        let s = last.unwrap();
        assert!(s.visible);
        assert_eq!(s.scale, 1.25);
        assert!(s.width < 600 && s.height < 450);
        assert!(s.scroll_x.abs_diff(150) <= 1 && s.scroll_y.abs_diff(75) <= 1);
    }
}
