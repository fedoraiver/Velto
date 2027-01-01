//! Resolve only the two visible dock groups in the current workspace pass.
use super::{Interaction, Panel};
use egui::{Context, Rect};
use velto_protocol::session_view::Placement;

impl Interaction {
    /// None keeps the last committed orientation while a tab or divider moves.
    pub(crate) fn session_placement(
        &self,
        ctx: &Context,
        jobs: &[(Panel, Rect)],
    ) -> Option<Placement> {
        if self.previewing() || ctx.dragged_id().is_some() {
            return None;
        }
        // Jobs are in DropZone order until the panel scheduler runs. Measuring
        // both edges of the whole group excludes inactive tabs and other windows.
        let bounds = |panel| {
            jobs.iter()
                .zip(&self.zones)
                .find(|((p, _), _)| *p == panel)
                .map(|((_, body), zone)| zone.header.union(*body))
        };
        Some(
            match (bounds(Panel::Arrangement), bounds(Panel::SessionView)) {
                (Some(a), Some(b)) => placement(a, b),
                _ => Placement::Other,
            },
        )
    }
}

fn placement(a: Rect, b: Rect) -> Placement {
    if !a.is_positive() || !b.is_positive() || !a.is_finite() || !b.is_finite() {
        return Placement::Other;
    }
    // Node::paint leaves four points between siblings. An intervening panel
    // disqualifies a pair even when the outer edges happen to line up.
    let adjacent = |gap: f32| (0.0..=4.5).contains(&gap);
    let aligned = |x: f32, y: f32| (x - y).abs() <= 0.5;
    if adjacent((a.left() - b.right()).max(b.left() - a.right()))
        && aligned(a.top(), b.top())
        && aligned(a.bottom(), b.bottom())
    {
        Placement::SideBySide
    } else if adjacent((a.top() - b.bottom()).max(b.top() - a.bottom()))
        && aligned(a.left(), b.left())
        && aligned(a.right(), b.right())
    {
        Placement::Stacked
    } else {
        Placement::Other
    }
}

#[cfg(test)]
mod tests {
    use super::{Placement::*, *};
    use crate::layout::{Node, Op, Side, Workspace};
    use egui::{Id, Pos2, RawInput, vec2};

    #[test]
    fn session_view_compares_both_edges_and_requires_neighbors() {
        let a = Rect::from_min_size(Pos2::ZERO, vec2(360., 210.));
        let right = Rect::from_min_size(egui::pos2(364., 0.), vec2(200., 210.));
        let below = Rect::from_min_size(egui::pos2(0., 214.), vec2(360., 145.));
        for (b, expected) in [
            (right, SideBySide),
            (below, Stacked),
            (right.translate(vec2(0., 0.25)), SideBySide),
            (right.translate(vec2(0., 4.)), Other),
            (below.translate(vec2(4., 0.)), Other),
            (
                Rect::from_min_max(right.min, right.max - vec2(0., 3.)),
                Other,
            ),
            (
                Rect::from_min_max(below.min + vec2(2., 0.), below.max),
                Other,
            ),
            (right.translate(vec2(150., 0.)), Other),
            (right.translate(vec2(-10., 0.)), Other),
            (a, Other),
            (Rect::NOTHING, Other),
        ] {
            assert_eq!(placement(a, b), expected);
            assert_eq!(placement(b, a), expected);
        }
    }

    #[test]
    fn session_view_uses_active_dock_jobs_and_ignores_resize_previews() {
        let ctx = Context::default();
        let mut dock = Interaction::default();
        let mut workspace = Workspace {
            root: Some(Node::tabs(&[Panel::Arrangement])),
            ..Default::default()
        };
        let mut frame = |workspace: &mut Workspace, dragging: bool| {
            let mut placement = None;
            let mut output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 640.))),
                    ..Default::default()
                },
                |ui| {
                    let rect = ui.available_rect_before_wrap();
                    let jobs = workspace.draw(
                        ui,
                        rect,
                        &Default::default(),
                        false,
                        &Default::default(),
                        &mut dock,
                    );
                    if dragging {
                        ui.ctx().set_dragged_id(Id::new("divider"));
                    }
                    placement = dock.session_placement(ui.ctx(), &jobs);
                    if dragging {
                        ui.ctx().stop_dragging();
                    }
                },
            );
            output.textures_delta.clear();
            placement
        };
        for (side, expected) in [
            (Side::Left, SideBySide),
            (Side::Right, SideBySide),
            (Side::Above, Stacked),
            (Side::Below, Stacked),
            (Side::Center, Other),
        ] {
            workspace.apply(Op::Move(Panel::SessionView, Some(Panel::Arrangement), side));
            assert_eq!(frame(&mut workspace, true), None);
            assert_eq!(frame(&mut workspace, false), Some(expected));
        }
        workspace.apply(Op::Detach(Panel::SessionView));
        assert_eq!(frame(&mut workspace, false), Some(Other));
    }
}
