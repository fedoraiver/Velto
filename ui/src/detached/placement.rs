use egui::{Pos2, Rect, Vec2, pos2, vec2};
use std::{mem::size_of, ptr::null};
use windows_sys::Win32::{
    Foundation::{LPARAM, RECT},
    Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO},
    UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
};

#[derive(Clone, Copy)]
pub(super) struct Monitor {
    pub work: Rect,
    pub scale: f32,
}

pub(super) fn monitors() -> Vec<Monitor> {
    let mut monitors = Vec::new();
    // SAFETY: The callback borrows this vector only during the synchronous call.
    unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            null(),
            Some(collect_monitor),
            (&raw mut monitors) as LPARAM,
        );
    }
    monitors
}

unsafe extern "system" fn collect_monitor(
    handle: HMONITOR,
    _: HDC,
    _: *mut RECT,
    data: LPARAM,
) -> i32 {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: Win32 supplies the monitor handle and writes to the local struct.
    if unsafe { GetMonitorInfoW(handle, &mut info) } != 0 {
        let RECT {
            left,
            top,
            right,
            bottom,
        } = info.rcWork;
        let work = Rect::from_min_max(
            pos2(left as f32, top as f32),
            pos2(right as f32, bottom as f32),
        );
        if work.is_positive() {
            let (mut x, mut y) = (0, 0);
            // Use effective DPI, as winit does for monitor scales.
            // SAFETY: Both output parameters refer to live local integers.
            let ok = unsafe { GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut x, &mut y) } == 0;
            let scale = if ok && x != 0 { x as f32 / 96. } else { 1. };
            // SAFETY: `monitors` passed a unique pointer to its live vector.
            unsafe { &mut *(data as *mut Vec<Monitor>) }.push(Monitor { work, scale });
        }
    }
    1
}

pub(super) fn position(
    points: Pos2,
    saved_scale: Option<f32>,
    size: Vec2,
    current_scale: f32,
    zoom: f32,
    monitors: &[Monitor],
) -> Pos2 {
    let saved_scale = saved_scale.filter(|scale| scale.is_finite() && *scale > 0.);
    // All comparisons are in virtual desktop pixels. egui will multiply the
    // command position by the current viewport scale, even for a different display.
    let intended = points * saved_scale.unwrap_or(current_scale);
    if monitors
        .iter()
        .any(|monitor| reachable(intended, size.x, zoom, monitor))
    {
        return intended / current_scale;
    }

    if saved_scale.is_none() {
        // Older layouts stored only points. Try each monitor's own scale if
        // interpreting them at the current window's scale would hide the title.
        for monitor in monitors {
            let candidate = points * (monitor.scale * zoom);
            if reachable(candidate, size.x, zoom, monitor) {
                return candidate / current_scale;
            }
        }
    }

    let Some(nearest) = monitors.iter().min_by(|a, b| {
        a.work
            .distance_sq_to_pos(intended)
            .total_cmp(&b.work.distance_sq_to_pos(intended))
    }) else {
        return intended / current_scale;
    };
    let frame_size = (size * zoom + vec2(16., 40.)) * nearest.scale;
    let last = (nearest.work.max - frame_size).max(nearest.work.min);
    intended.clamp(nearest.work.min, last) / current_scale
}

fn reachable(pos: Pos2, width: f32, zoom: f32, monitor: &Monitor) -> bool {
    // Allow frames to straddle edges as long as a usable part of the native
    // title bar is inside a work area. The first few pixels are resize borders.
    let title = Rect::from_min_size(
        pos + vec2(8., 8.) * monitor.scale,
        vec2(width * zoom, 24.) * monitor.scale,
    );
    let grip = title.intersect(monitor.work).size();
    grip.x >= 48. * monitor.scale && grip.y >= 12. * monitor.scale
}
