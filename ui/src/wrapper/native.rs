//! The vendor's client and the Wrapper viewport have independent sizes.
use super::{
    frame::NativeFit,
    geometry::{Geometry, pixel_position},
};
use egui::{Rect, ScrollArea, Sense, Ui, Vec2, scroll_area};
use serde::Deserialize;
use serde_json::Value;
use velto_protocol::editor_surface::{EditorMetrics, ScaleStatus};

pub(super) fn display_scale(ui: &Ui) -> f32 {
    ui.input(|i| {
        i.viewport()
            .native_pixels_per_point
            .unwrap_or(i.pixels_per_point())
    })
}

pub(super) fn metrics(row: &Value) -> Option<EditorMetrics> {
    if row["editor_open"] != true {
        return None;
    }
    EditorMetrics::deserialize(&row["editor_metrics"])
        .ok()
        .filter(EditorMetrics::is_valid)
}

#[cfg(all(windows, target_arch = "x86_64"))]
pub(super) fn can_zoom(
    metrics: Option<EditorMetrics>,
    scale: f32,
    dpi: u32,
    presented: Option<[u32; 2]>,
) -> bool {
    metrics.is_some_and(|m| {
        m.scale_status == ScaleStatus::Applied
            && m.scale == scale
            && m.dpi == dpi
            && presented == Some([m.width, m.height])
    })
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

// Keep one pixel-aligned rectangle for native placement and input regardless
// of the destination rectangle used to display a retained texture.
fn client_rect(slot: Rect, size: Vec2, pixels: f32, anchor: Vec2) -> Rect {
    let min = pixel_position(slot.min, pixels).to_vec2().ceil();
    let extent = (size * pixels).round();
    let origin = if anchor == Vec2::ZERO {
        min
    } else {
        let max = pixel_position(slot.max, pixels).to_vec2().floor();
        min + (max - min - extent).max(Vec2::ZERO) * anchor
    };
    Rect::from_min_max(
        (origin / pixels).to_pos2(),
        ((origin + extent) / pixels).to_pos2(),
    )
}

pub(super) fn show(
    ui: &mut Ui,
    geometry: &mut Geometry,
    id: &str,
    scale: f32,
    fit: NativeFit,
    mut paint: impl FnMut(&mut Ui, Rect, &egui::Response),
) {
    let available = ui.available_rect_before_wrap();
    if !available.is_positive() {
        return;
    }
    let size = fit.client();
    let widget = ui.make_persistent_id(("native-client", id));
    let pixels = ui.ctx().pixels_per_point();
    let body = available.intersect(ui.clip_rect());
    if fit.previewing() && !body.is_positive() {
        return;
    }
    if let Some(rect) = fit.preview_rect(ui, body) {
        // The preview never allocates the old client's full size. In particular
        // no ScrollArea may reserve space or intercept the corner drag here.
        ui.shrink_clip_rect(body);
        ui.allocate_space(available.size());
        let response = ui.interact(rect, widget, Sense::hover());
        response.surrender_focus();
        paint(ui, rect, &response);
        geometry.register(ui, id, client_rect(body, size, pixels, fit.anchor()), scale);
        return;
    }
    let mut register = |ui: &mut Ui, anchor: Vec2| {
        let (_, mut slot) = ui.allocate_space(size);
        if anchor != Vec2::ZERO {
            slot.max = available.max;
        }
        let rect = client_rect(slot, size, pixels, anchor);
        let response = ui.interact(rect, widget, Sense::click_and_drag());
        paint(ui, rect, &response);
        geometry.register(ui, id, rect, scale);
    };
    if size.x <= available.width() && size.y <= available.height() {
        register(ui, fit.anchor());
    } else {
        // The editor owns both drags and wheel input. egui can keep smoothing
        // one wheel event over several passes after the editor consumed it.
        ui.spacing_mut().scroll.floating = false;
        ScrollArea::both()
            .id_salt(("native-editor", id))
            .scroll_source(scroll_area::ScrollSource::SCROLL_BAR)
            .content_margin(0.)
            .min_scrolled_width(0.)
            .min_scrolled_height(0.)
            .auto_shrink(false)
            .show_viewport(ui, |ui, viewport| {
                ui.shrink_clip_rect(viewport.translate(ui.max_rect().min.to_vec2()));
                register(ui, Vec2::ZERO);
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Pos2, RawInput, Rect, ViewportId, vec2};

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn wrapper_zoom_requires_matching_applied_metrics_and_presented_dimensions() {
        let row = serde_json::json!({"editor_open": true, "editor_metrics": {
            "width": 1200, "height": 720, "dpi": 144, "scale": 1.25, "scale_status": "applied"
        }});
        let client = metrics(&row);
        let presented = Some([1200, 720]);
        assert!(can_zoom(client, 1.25, 144, presented));
        assert!(!can_zoom(None, 1.25, 144, presented));
        assert!(!can_zoom(client, 1., 144, presented));
        assert!(!can_zoom(client, 1.25, 96, presented));
        for size in [None, Some([1200, 719]), Some([1199, 720])] {
            assert!(!can_zoom(client, 1.25, 144, size));
        }
        let mut view = crate::wrapper::View::default();
        assert!(view.zoom_enabled(None, 1., 96));
        view.mode = crate::wrapper::Mode::Native;
        assert!(!view.zoom_enabled(Some(&row), 1.25, 144));
        view.open = true;
        assert!(!view.zoom_enabled(Some(&row), 1.25, 144));
        view.fallback("Placement failed");
        assert!(!view.zoom_enabled(Some(&row), 1.25, 144));
    }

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
