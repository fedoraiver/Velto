use super::{
    Mode,
    hit_test::{Hit, Layout, Window, screen_point},
};
use egui::{ResizeDirection::*, *};

fn normal() -> Window {
    Window {
        size: [1200, 750],
        dpi: 144,
        can_resize: true,
    }
}

#[test]
fn failed_resize_hook_keeps_client_buttons_but_failed_frame_removal_rolls_back() {
    for (ready, hook, expected) in [
        (true, Some(1), Mode::Subclass(1)),
        (true, None, Mode::Client),
        (false, Some(1), Mode::Native),
    ] {
        let mut decorations = Vec::new();
        let mode = Mode::configure(
            |enabled| decorations.push(enabled),
            || ready,
            || {
                assert!(ready, "A decorated frame must keep its native hit testing");
                hook
            },
        );
        assert_eq!(mode, expected);
        if ready {
            assert_eq!(decorations, [false]);
        } else {
            assert_eq!(decorations, [false, true]);
        }
    }
}

#[test]
fn signed_screen_coordinates_survive_monitor_boundaries() {
    for [x, y] in [[-1920i32, -1080], [128, -1], [-32768, 32767], [0, 0]] {
        let packed = ((y as u16 as u32) << 16) | x as u16 as u32;
        assert_eq!(screen_point(packed as isize), [x, y]);
    }
}

#[test]
fn all_eight_resize_grips_follow_window_dpi() {
    let mut window = normal();
    for (point, direction) in [
        ([5, 300], West),
        ([1194, 300], East),
        ([600, 5], North),
        ([600, 744], South),
        ([0, 11], NorthWest),
        ([1188, 0], NorthEast),
        ([11, 749], SouthWest),
        ([1199, 738], SouthEast),
    ] {
        assert_eq!(window.hit(point, None), Some(Hit::Resize(direction)));
    }
    for point in [[6, 6], [1193, 743], [600, 20], [30, 10]] {
        assert_eq!(window.hit(point, None), Some(Hit::Client));
    }
    for point in [[-1, 0], [0, -1], [1200, 500], [500, 750]] {
        assert_eq!(window.hit(point, None), None);
    }
    window.dpi = 96;
    assert_eq!(window.hit([600, 4], None), Some(Hit::Client));
    assert_eq!(window.hit([600, 3], None), Some(Hit::Resize(North)));
}

#[test]
fn zoomed_caption_buttons_are_client_input_in_both_window_states() {
    let mut window = normal();
    let viewport = Rect::from_min_size(Pos2::ZERO, vec2(640., 400.));
    // 150% monitor DPI and 125% application zoom.
    let layout = Layout::new(viewport, 1.875, 1.5);
    for can_resize in [true, false] {
        window.can_resize = can_resize;
        for point in [[1050, 8], [1080, 20], [1124, 52], [1049, 20], [1125, 20]] {
            let hit = window.hit(point, layout);
            assert_eq!(hit, Some(Hit::Client));
            #[cfg(windows)]
            assert_eq!(
                super::windows::hit_code(hit),
                windows_sys::Win32::UI::WindowsAndMessaging::HTCLIENT
            );
        }
    }
    assert_eq!(window.hit([1199, 0], layout), Some(Hit::Client));
    assert_eq!(window.hit([1100, 0], layout), Some(Hit::Client));
}

#[test]
fn stale_resize_scale_expires_on_resize_or_dpi_change() {
    let mut window = normal();
    let viewport = Rect::from_min_size(Pos2::ZERO, vec2(1000., 625.));
    let layout = Layout::new(viewport, 1.2, 1.5);
    assert_eq!(window.hit([1110, 5], layout), Some(Hit::Client));
    assert_eq!(window.hit([700, 5], layout), Some(Hit::Client));
    window.size[0] += 100;
    assert_eq!(window.hit([700, 5], layout), Some(Hit::Resize(North)));
    window.size[0] -= 100;
    window.dpi = 192;
    assert_eq!(window.hit([1110, 15], layout), Some(Hit::Client));
    assert_eq!(window.hit([700, 7], layout), Some(Hit::Resize(North)));
    let viewport = Rect::from_min_size(Pos2::ZERO, vec2(600., 375.));
    let refreshed = Layout::new(viewport, 2., 2.);
    assert_eq!(window.hit([1060, 15], refreshed), Some(Hit::Client));
}

#[test]
fn invalid_or_missing_layout_leaves_client_controls_reachable() {
    let window = normal();
    let viewport = Rect::from_min_size(Pos2::ZERO, vec2(800., 500.));
    for layout in [
        None,
        Layout::new(viewport, f32::NAN, 1.5),
        Layout::new(viewport, 1.5, 0.),
        Layout::new(Rect::NOTHING, 1.5, 1.5),
        Layout::new(Rect::EVERYTHING, 1.5, 1.5),
    ] {
        assert_eq!(window.hit([1100, 15], layout), Some(Hit::Client));
        assert_eq!(window.hit([700, 0], layout), Some(Hit::Resize(North)));
    }
}

#[test]
fn only_the_undecorated_fallback_starts_client_resize_drags() {
    for (mode, maximized) in [
        (Mode::Client, false),
        (Mode::Client, true),
        (Mode::Subclass(0), false),
        (Mode::Native, false),
    ] {
        let ctx = Context::default();
        let run = |events| {
            let mut input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800., 500.))),
                events,
                ..Default::default()
            };
            let root = input.viewports.entry(ViewportId::ROOT).or_default();
            root.maximized = Some(maximized);
            root.native_pixels_per_point = Some(1.5);
            let mut out = ctx.run_ui(input, |ui| mode.update(ui));
            out.textures_delta.clear();
            out.viewport_output
                .remove(&ViewportId::ROOT)
                .unwrap()
                .commands
        };
        run(vec![]);
        for (pos, direction) in [
            (pos2(1., 250.), West),
            (pos2(799., 250.), East),
            (pos2(400., 1.), North),
            (pos2(400., 499.), South),
            (pos2(1., 1.), NorthWest),
            (pos2(799., 1.), NorthEast),
            (pos2(1., 499.), SouthWest),
            (pos2(799., 499.), SouthEast),
        ] {
            let button = |pressed| Event::PointerButton {
                pos,
                pressed,
                button: PointerButton::Primary,
                modifiers: Modifiers::NONE,
            };
            assert!(run(vec![Event::PointerMoved(pos)]).is_empty());
            let press = run(vec![button(true)]);
            if matches!(mode, Mode::Client) && !maximized {
                assert_eq!(press, [ViewportCommand::BeginResize(direction)]);
            } else {
                assert!(press.is_empty());
            }
            assert!(run(vec![button(false)]).is_empty());
        }
    }
}
