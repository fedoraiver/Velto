//! AppKit is confined to the isolated worker's main thread. Geometry and
//! input validation are also exercised without constructing the application.
#[path = "transport.rs"]
mod transport;
use velto_local::editor::Input;
use velto_protocol::editor_surface::{EditorMetrics, EditorSurface, ScaleStatus};

#[cfg(not(test))]
#[path = "cocoa_window.rs"]
mod native;
#[cfg(not(test))]
pub(super) use native::{Window, pump};
pub(super) use transport::{Binding, FrameWatch, Handoff};

fn metrics(points: [f64; 2], backing: f64, zoom: Option<f32>) -> Option<EditorMetrics> {
    let scale = zoom.unwrap_or(1.);
    let pixels = points.map(|v| (v * backing * f64::from(scale)).round());
    if !(1.0..=8.0).contains(&backing) || points.iter().any(|v| !(1.0..=8192.0).contains(v)) {
        return None;
    }
    let result = EditorMetrics {
        width: pixels[0] as u32,
        height: pixels[1] as u32,
        dpi: (96. * backing).round() as u32,
        scale,
        scale_status: if zoom.is_some() {
            ScaleStatus::Applied
        } else {
            ScaleStatus::Unrequested
        },
    };
    result.is_valid().then_some(result)
}

#[derive(Default)]
pub(super) struct Route {
    button: Option<u16>,
    pub(super) focused: bool,
    keys: [u64; 4],
}

impl Route {
    pub(super) fn accepts(&mut self, surface: EditorSurface, event: Input) -> bool {
        let Some(key) = surface
            .stream
            .filter(|_| surface.visible && surface.ready_for_worker())
        else {
            return false;
        };
        let held = self.button.is_some();
        if !transport::accepts(event, [key.width, key.height], held, self.focused) {
            return false;
        }
        let inside = || {
            let x = i32::from(event.x) - surface.scroll_x as i32;
            let y = i32::from(event.y) - surface.scroll_y as i32;
            (0..surface.width as i32).contains(&x)
                && (0..surface.height as i32).contains(&y)
                && !surface.occlusions.as_slice().iter().any(|r| {
                    (i32::from(r.left)..i32::from(r.right)).contains(&(surface.x + x))
                        && (i32::from(r.top)..i32::from(r.bottom)).contains(&(surface.y + y))
                })
        };
        match event.kind {
            Input::DOWN | Input::DOUBLE if !held && inside() => {
                self.button = Some(event.code);
                self.focused = true;
                true
            }
            Input::UP if self.button == Some(event.code) => {
                self.button = None;
                true
            }
            Input::MOVE => held || inside(),
            Input::WHEEL | Input::HORIZONTAL => inside(),
            Input::KEY_DOWN | Input::KEY_UP => {
                let slot = &mut self.keys[usize::from(event.code / 64)];
                let bit = 1 << (event.code % 64);
                if event.kind == Input::KEY_DOWN {
                    *slot |= bit;
                } else if *slot & bit != 0 {
                    *slot &= !bit;
                } else {
                    return false;
                }
                true
            }
            Input::CHAR | Input::LEAVE | Input::MODIFIERS => true,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use velto_protocol::editor_surface::{EditorStream, Occlusion, Occlusions};

    fn surface() -> EditorSurface {
        let mut occlusions = Occlusions::EMPTY;
        occlusions
            .push(Occlusion {
                left: 11,
                top: 22,
                right: 13,
                bottom: 25,
            })
            .unwrap();
        EditorSurface {
            x: 10,
            y: 20,
            width: 32,
            height: 24,
            scroll_x: 5,
            scroll_y: 7,
            visible: true,
            scale: 1.25,
            occlusions,
            stream: Some(EditorStream {
                nonce: [3; 16],
                width: 128,
                height: 96,
            }),
        }
    }

    #[test]
    fn cocoa_points_backing_and_zoom_are_applied_once() {
        let initial = metrics([600., 360.], 2., None).unwrap();
        assert_eq!(
            (initial.width, initial.height, initial.dpi),
            (1200, 720, 192)
        );
        assert_eq!(initial.scale_status, ScaleStatus::Unrequested);
        let scaled = metrics([600., 360.], 2., Some(1.25)).unwrap();
        assert_eq!((scaled.width, scaled.height, scaled.dpi), (1500, 900, 192));
        assert_eq!(scaled.scale_status, ScaleStatus::Applied);
        for size in [[0., 100.], [f64::NAN, 1.], [8192., 8192.]] {
            assert!(metrics(size, 2., Some(2.)).is_none());
        }
        assert!(metrics([20., 30.], 1., Some(f32::NAN)).is_none());
        assert!(metrics([20., 30.], f64::INFINITY, None).is_none());
    }

    #[test]
    fn cocoa_input_requires_a_visible_uncovered_press_and_balanced_release() {
        let s = surface();
        let mut route = Route::default();
        let e = |kind, code, x, y| Input {
            kind,
            code,
            x,
            y,
            modifiers: Input::COMMAND,
        };
        assert!(!route.accepts(s, e(Input::KEY_DOWN, 65, 0, 0)));
        for (x, y) in [(4, 7), (5, 6), (37, 10), (12, 31), (6, 9), (7, 11)] {
            assert!(!route.accepts(s, e(Input::DOWN, 0, x, y)));
            assert!(!route.accepts(s, e(Input::HORIZONTAL, 120, x, y)));
        }
        let down = e(Input::DOWN, 0, 8, 11);
        assert!(!route.accepts(
            EditorSurface {
                visible: false,
                ..s
            },
            down
        ));
        assert!(!route.accepts(EditorSurface { stream: None, ..s }, down));
        assert!(!route.accepts(
            s,
            Input {
                modifiers: 128,
                ..down
            }
        ));
        assert!(route.accepts(s, down));
        assert!(!route.accepts(s, down));
        assert!(route.accepts(s, e(Input::MOVE, 0, -40, 500)));
        assert!(!route.accepts(s, e(Input::UP, 1, 5, 7)));
        assert!(route.accepts(s, e(Input::UP, 0, -40, 500)));
        assert!(!route.accepts(s, e(Input::MOVE, 0, -40, 500)));
        assert!(route.accepts(s, e(Input::WHEEL, 120, 5, 7)));
        assert!(!route.accepts(s, e(Input::KEY_UP, 65, 0, 0)));
        assert!(route.accepts(s, e(Input::KEY_DOWN, 65, 0, 0)));
        assert!(route.accepts(s, e(Input::KEY_UP, 65, 0, 0)));
        assert!(route.accepts(s, e(Input::CHAR, 0x4e00, 0, 0)));
        assert!(!Route::default().accepts(s, e(Input::CHAR, 0x4e00, 0, 0)));
    }

    #[test]
    fn cocoa_retired_nonce_cannot_resume_input_on_a_replacement() {
        let now = std::time::Instant::now();
        let mut h = Handoff::default();
        let mut watch = FrameWatch::default();
        let old = surface().stream.unwrap();
        let new = EditorStream {
            nonce: [4; 16],
            ..old
        };
        assert_eq!(h.select(now, old, true, None), Binding::Start);
        assert_eq!(h.select(now, old, true, Some((old, false))), Binding::Use);
        assert!(watch.responsive(now, 1, false));
        h.ready();
        assert_eq!(h.select(now, old, true, Some((old, true))), Binding::Wait);
        h.hide();
        assert_eq!(h.select(now, old, true, None), Binding::Wait);
        assert_eq!(h.select(now, new, false, None), Binding::Wait);
        assert_eq!(h.select(now, new, true, None), Binding::Start);
        assert_eq!(
            h.select(now + transport::HANDOFF, new, false, None),
            Binding::Restore
        );
    }
}
