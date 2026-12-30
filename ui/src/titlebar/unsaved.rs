use super::{Geometry, Theme, tr};
use egui::{Rect, Sense, Ui, WidgetInfo, WidgetType, vec2};

impl Geometry {
    /// Take space from the caption even when clean. The window buttons stay fixed.
    pub(super) fn reserve_unsaved(&mut self, settings_left: bool) -> Rect {
        let width = self.drag.width().min(20.);
        self.drag.max.x -= width;
        if !settings_left {
            self.settings = self.settings.translate(vec2(-width, 0.));
        }
        Rect::from_min_max(
            self.minimize.left_top() - vec2(width, 0.),
            self.minimize.left_bottom(),
        )
    }
}

pub(super) fn paint(ui: &Ui, slot: Rect, theme: &Theme, zh: bool) {
    if slot.width() < 8. {
        return;
    }
    ui.painter_at(slot)
        .circle_filled(slot.center(), 4., theme.warning);
    let label = tr(zh, "Unsaved changes");
    let dot = ui.interact(slot, ui.id().with("unsaved"), Sense::hover());
    dot.widget_info(|| WidgetInfo::labeled(WidgetType::Image, dot.enabled(), &label));
    dot.on_hover_text(label);
}
