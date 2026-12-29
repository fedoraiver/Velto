use super::hit_test::{Hit, Layout, Window, screen_point};
use egui::{Pos2, Rect, ResizeDirection::*, pos2, vec2};

fn normal() -> Window {
    Window {
        size: [1200, 750],
        dpi: 144,
        can_resize: true,
        can_maximize: true,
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
fn snap_uses_zoomed_half_open_button_bounds_and_preserves_neighbors() {
    let window = normal();
    let viewport = Rect::from_min_size(Pos2::ZERO, vec2(640., 400.));
    let button = Rect::from_min_max(pos2(560., 4.), pos2(600., 28.));
    // 150% monitor DPI and 125% application zoom.
    let layout = Layout::new(viewport, 1.875, 1.5, Some(button));
    for point in [[1050, 8], [1124, 52]] {
        assert_eq!(window.hit(point, layout), Some(Hit::Maximize));
    }
    for point in [[1049, 20], [1125, 20], [1070, 7], [1070, 53], [750, 18]] {
        assert_eq!(window.hit(point, layout), Some(Hit::Client));
    }
    let covered = Layout::new(viewport, 1.875, 1.5, None);
    assert_eq!(window.hit([1070, 20], covered), Some(Hit::Client));
}

#[test]
fn maximized_windows_keep_restore_but_disable_resize() {
    let mut window = normal();
    let viewport = Rect::from_min_size(Pos2::ZERO, vec2(800., 500.));
    let button = Rect::from_min_max(pos2(720., 0.), pos2(760., 28.));
    let layout = Layout::new(viewport, 1.5, 1.5, Some(button));
    window.can_resize = false;
    assert_eq!(window.hit([1199, 0], layout), Some(Hit::Client));
    assert_eq!(window.hit([1100, 0], layout), Some(Hit::Maximize));
    window.can_maximize = false;
    assert_eq!(window.hit([1100, 0], layout), Some(Hit::Client));
}

#[test]
fn stale_button_expires_on_resize_or_dpi_change() {
    let mut window = normal();
    let viewport = Rect::from_min_size(Pos2::ZERO, vec2(1000., 625.));
    let button = Rect::from_min_max(pos2(920., 4.), pos2(960., 28.));
    let layout = Layout::new(viewport, 1.2, 1.5, Some(button));
    assert_eq!(window.hit([1110, 5], layout), Some(Hit::Maximize));
    assert_eq!(window.hit([700, 5], layout), Some(Hit::Client));
    window.size[0] += 100;
    assert_eq!(window.hit([1110, 15], layout), Some(Hit::Client));
    window.size[0] -= 100;
    window.dpi = 192;
    assert_eq!(window.hit([1110, 15], layout), Some(Hit::Client));
    assert_eq!(window.hit([700, 7], layout), Some(Hit::Resize(North)));
    let viewport = Rect::from_min_size(Pos2::ZERO, vec2(600., 375.));
    let button = Rect::from_min_max(pos2(520., 4.), pos2(560., 28.));
    let refreshed = Layout::new(viewport, 2., 2., Some(button));
    assert_eq!(window.hit([1060, 15], refreshed), Some(Hit::Maximize));
}

#[test]
fn invalid_or_missing_layout_leaves_client_controls_reachable() {
    let window = normal();
    let viewport = Rect::from_min_size(Pos2::ZERO, vec2(800., 500.));
    for layout in [
        None,
        Layout::new(viewport, f32::NAN, 1.5, Some(viewport)),
        Layout::new(viewport, 1.5, 0., Some(viewport)),
        Layout::new(viewport, 1.5, 1.5, Some(Rect::NOTHING)),
        Layout::new(viewport, 1.5, 1.5, Some(Rect::EVERYTHING)),
    ] {
        assert_eq!(window.hit([1100, 15], layout), Some(Hit::Client));
        assert_eq!(window.hit([700, 0], layout), Some(Hit::Resize(North)));
    }
}
