//! Placement policy, shared with the silent worker tests. No Win32 calls.
use velto_protocol::editor_surface::{EditorStream, EditorSurface, ScaleStatus};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    HWND_TOP, SW_HIDE, SW_SHOWMAXIMIZED, SW_SHOWNOACTIVATE, WINDOWINFO, WS_CLIPCHILDREN,
    WS_DISABLED, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_MAXIMIZE,
    WS_MINIMIZE, WS_OVERLAPPEDWINDOW, WS_POPUP, WS_VISIBLE,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Detach {
    Restore,
    Close,
}

impl Detach {
    pub(super) fn show_command(self, original: u32) -> u32 {
        match self {
            Self::Close => SW_HIDE as u32,
            Self::Restore if original == SW_SHOWMAXIMIZED as u32 => original,
            Self::Restore => SW_SHOWNOACTIVATE as u32,
        }
    }
}

pub(super) fn styles(style: u32) -> (u32, u32) {
    // SetWindowPlacement restores visibility and the normal/maximized state.
    let original = style & !(WS_VISIBLE | WS_MAXIMIZE | WS_MINIMIZE);
    let popup = (original & !WS_OVERLAPPEDWINDOW) | WS_POPUP | WS_CLIPCHILDREN;
    (original, popup)
}

/// A cross-thread Win32 owner would share the studio's mouse capture with
/// the plug-in. Keep the unowned source out of activation and shell UI.
pub(super) fn capture_style(extended: u32) -> u32 {
    (extended & !WS_EX_APPWINDOW) | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE
}

pub(super) fn isolated(owned: bool, extended: u32) -> bool {
    !owned && extended == capture_style(extended)
}

/// A real hit on the editor may activate this tool window. Placement itself
/// never activates it or joins its input queue to the studio.
pub(super) fn direct_style(extended: u32) -> u32 {
    capture_style(extended) & !WS_EX_NOACTIVATE
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Order {
    Above,
    After(HWND),
    Retry,
}

/// Prefer the normal window immediately above Studio. HWND_TOP can silently
/// leave a background worker below it. Never anchor to a topmost window.
pub(super) fn order(
    studio: HWND,
    root: HWND,
    previous: impl Fn(HWND) -> HWND,
    extended: impl Fn(HWND) -> Option<u32>,
) -> Order {
    let anchor = previous(studio);
    let mut window = anchor;
    for _ in 0..256 {
        if window == root {
            return Order::Above;
        }
        if window.is_null() || extended(window).is_some_and(|style| style & WS_EX_TOPMOST != 0) {
            break;
        }
        if window == studio {
            return Order::Retry;
        }
        window = previous(window);
    }
    // The stack can change while walking it. Recheck the exact predecessor
    // and its band before using it as an insertion point.
    if previous(studio) != anchor {
        return Order::Retry;
    }
    if anchor.is_null() {
        return Order::After(HWND_TOP);
    }
    match extended(anchor) {
        None => Order::Retry,
        Some(style) if style & WS_EX_TOPMOST != 0 => Order::After(HWND_TOP),
        Some(_) => Order::After(anchor),
    }
}

pub(super) fn juce(class: &[u16]) -> bool {
    let Some((prefix, suffix)) = class.split_at_checked(5) else {
        return false;
    };
    prefix.iter().copied().eq("JUCE_".encode_utf16())
        && !suffix.is_empty()
        && suffix
            .iter()
            .all(|&c| u8::try_from(c).is_ok_and(|c| c.is_ascii_hexdigit()))
}

pub(super) fn studio(expected: u32, actual: u32, class: &[u16], title: &[u16]) -> bool {
    // winit's default class is shared by the studio and detached viewports.
    expected != 0
        && actual == expected
        && class.iter().copied().eq("Window Class".encode_utf16())
        && crate::desktop_focus::studio_title(title)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Plan {
    Forget,
    Restore,
    Hide,
    Show {
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Viewport {
    pub origin: (i32, i32),
    pub bounds: (i32, i32, i32, i32),
}

/// Scroll and desktop placement stay in physical pixels. Only the final
/// window region and relayed pointer positions use the HWND's own units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FramePixels {
    physical: (i32, i32),
    logical: (i32, i32),
}

impl FramePixels {
    pub(super) fn new(physical: (i32, i32), logical: (i32, i32)) -> Option<Self> {
        (logical.0 > 0 && logical.1 > 0 && logical.0 <= physical.0 && logical.1 <= physical.1)
            .then_some(Self { physical, logical })
    }

    /// Map physical pixel centers. Captured drags can leave any client edge.
    pub(super) fn point(self, x: i16, y: i16) -> [i32; 2] {
        let axis = |p: i16, physical: i32, logical: i32| {
            let center = (2 * i64::from(p) + 1) * i64::from(logical);
            center.div_euclid(2 * i64::from(physical)) as i32
        };
        [
            axis(x, self.physical.0, self.logical.0),
            axis(y, self.physical.1, self.logical.1),
        ]
    }

    /// Windows can quantize a virtualized popup's origin by one physical
    /// pixel. Keep the authorized screen edges fixed relative to the actual
    /// origin. A negative first edge still anchors all the occlusion offsets.
    pub(super) fn rebase(self, view: Viewport, actual: (i32, i32)) -> Option<Viewport> {
        let dx = view.origin.0.checked_sub(actual.0)?;
        let dy = view.origin.1.checked_sub(actual.1)?;
        if dx.unsigned_abs() > u32::from(self.physical.0 != self.logical.0)
            || dy.unsigned_abs() > u32::from(self.physical.1 != self.logical.1)
        {
            return None;
        }
        let (l, t, r, b) = view.bounds;
        Some(Viewport {
            origin: actual,
            bounds: (l + dx, t + dy, r + dx, b + dy),
        })
    }

    /// Keep only whole logical pixels inside the viewport. Remove every
    /// logical pixel touched by a hole, including fractions at either edge.
    pub(super) fn region(
        self,
        (l, t, r, b): (i32, i32, i32, i32),
        hole: bool,
        guard: i32,
    ) -> (i32, i32, i32, i32) {
        let edge = |p: i32, physical: i32, logical: i32, up: bool| {
            let scaled = i64::from(p.clamp(0, physical)) * i64::from(logical);
            let bias = if up { physical - 1 } else { 0 };
            let rounded = ((scaled + i64::from(bias)) / i64::from(physical)) as i32;
            (rounded + if up { guard } else { -guard }).clamp(0, logical)
        };
        let x = |p, up| edge(p, self.physical.0, self.logical.0, up);
        let y = |p, up| edge(p, self.physical.1, self.logical.1, up);
        let (left, top) = (x(l, !hole), y(t, !hole));
        (left, top, x(r, hole).max(left), y(b, hole).max(top))
    }
}

/// A viewport beyond the client is empty, never a request to shift content.
pub(super) fn viewport(surface: EditorSurface, plan: Plan, client: (i32, i32)) -> Option<Viewport> {
    let Plan::Show {
        x,
        y,
        width,
        height,
    } = plan
    else {
        return None;
    };
    let left = i32::try_from(surface.scroll_x).ok()?;
    let top = i32::try_from(surface.scroll_y).ok()?;
    let right = left.checked_add(width)?.min(client.0);
    let bottom = top.checked_add(height)?.min(client.1);
    if left >= right || top >= bottom {
        return None;
    }
    Some(Viewport {
        origin: (x.checked_sub(left)?, y.checked_sub(top)?),
        bounds: (left, top, right, bottom),
    })
}

pub(super) fn plan(surface: EditorSurface, same_frame: bool, owner: Option<&WINDOWINFO>) -> Plan {
    if !same_frame {
        return Plan::Forget;
    }
    let Some(owner) = owner else {
        return Plan::Restore;
    };
    if !surface.visible || owner.dwStyle & (WS_VISIBLE | WS_MINIMIZE | WS_DISABLED) != WS_VISIBLE {
        return Plan::Hide;
    }
    // rcClient is in screen coordinates. Both inputs already use physical
    // pixels, including negative origins on displays left of the primary.
    let r = owner.rcClient;
    let (Some(x), Some(y)) = (r.left.checked_add(surface.x), r.top.checked_add(surface.y)) else {
        return Plan::Hide;
    };
    let width = r.right.saturating_sub(x).min(surface.width as i32);
    let height = r.bottom.saturating_sub(y).min(surface.height as i32);
    if width <= 0 || height <= 0 {
        Plan::Hide
    } else {
        Plan::Show {
            x,
            y,
            width,
            height,
        }
    }
}

/// A temporary hide can resume the same stream. Once the desktop has
/// closed it, remember the spent key without pinning the worker's mapping.
pub(super) fn suspend_capture<C>(
    capture: &mut Option<C>,
    handoff: &mut capture_policy::Handoff,
    pause: impl FnOnce(&mut C) -> (EditorStream, bool),
) {
    if let Some((key, true)) = capture.as_mut().map(pause) {
        handoff.missing(key);
        *capture = None;
    }
}

/// A rack admits at most 16 instances. Allow one full set of retiring
/// sessions while a resize replaces them. A stuck driver must keep its
/// permit until the thread actually exits.
static THREADS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
pub(super) struct CapturePermit(());
impl CapturePermit {
    pub(super) fn acquire() -> Option<Self> {
        use std::sync::atomic::Ordering::Relaxed;
        THREADS
            .try_update(Relaxed, Relaxed, |count| (count < 32).then_some(count + 1))
            .ok()?;
        Some(Self(()))
    }
}
impl Drop for CapturePermit {
    fn drop(&mut self) {
        THREADS.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    }
}

#[path = "transport.rs"]
mod transport;
pub(super) use transport::{FrameWatch, accepts};

// The test worker omits the native rack. Exercise its actual dispatcher
// against simulated child windows next to the transport admission tests.
#[cfg(test)]
#[path = "input_policy.rs"]
mod input_policy;

/// Cache refusals too. A move or scroll must not retry a plug-in callback
/// on every UI pump. Hiding a tab keeps the last visible request intact.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Negotiation {
    pub dpi: u32,
    pub zoom: f32,
    pub status: ScaleStatus,
}

impl Negotiation {
    pub(super) fn update(
        previous: Option<Self>,
        dpi: u32,
        zoom: f32,
        apply: impl FnOnce(u32, f32) -> ScaleStatus,
    ) -> Self {
        if let Some(p) = previous.filter(|p| p.dpi == dpi && p.zoom == zoom) {
            return p;
        }
        Self {
            dpi,
            zoom,
            status: apply(dpi, zoom),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Foundation::RECT;

    #[test]
    fn texture_watch_distinguishes_static_clients_from_a_stalled_capture() {
        use std::time::{Duration, Instant};
        let mut watch = FrameWatch::default();
        let t = Instant::now();
        let later = t + Duration::from_secs(4);
        assert!(watch.responsive(t, 0, false));
        assert!(!watch.responsive(later, 0, false));
        assert!(watch.responsive(later, 1, false));
        assert!(watch.responsive(later, 1, true));
        let idle = later + Duration::from_secs(90);
        assert!(watch.responsive(idle, 1, false));
        assert!(watch.responsive(idle, 1, true));
        assert!(watch.responsive(idle, 2, true));
        assert!(watch.responsive(idle, 2, true));
        assert!(!watch.responsive(idle + Duration::from_secs(3), 2, false));
        assert!(watch.responsive(idle + Duration::from_secs(3), 3, false));
    }

    #[test]
    fn texture_input_never_starts_outside_or_accepts_arbitrary_messages() {
        use velto_local::editor::Input;
        let size = [800, 600];
        let press = Input {
            kind: Input::DOWN,
            code: 0,
            x: 799,
            y: 599,
            modifiers: Input::CTRL,
        };
        assert!(accepts(press, size, false, false));
        for p in [Input { x: 800, ..press }, Input { y: -1, ..press }] {
            assert!(!accepts(p, size, true, true));
            for kind in [Input::MOVE, Input::UP] {
                assert!(accepts(Input { kind, ..p }, size, true, false));
                assert!(!accepts(Input { kind, ..p }, size, false, true));
            }
        }
        for kind in [Input::KEY_DOWN, Input::KEY_UP, Input::CHAR] {
            let key = Input {
                kind,
                code: 65,
                ..press
            };
            assert!(!accepts(key, size, false, false));
            assert!(accepts(key, size, false, true));
        }
        for kind in [Input::MOVE, Input::LEAVE, Input::MODIFIERS] {
            let event = Input { kind, ..press };
            assert!(accepts(event, size, false, true));
            assert!(!accepts(Input { code: 1, ..event }, size, false, true));
        }
        let leave = Input {
            kind: Input::LEAVE,
            ..press
        };
        assert!(!accepts(leave, size, true, true));
        for malformed in [
            Input { kind: 255, ..press },
            Input { code: 255, ..press },
            Input {
                kind: Input::KEY_DOWN,
                code: 65535,
                ..press
            },
            Input {
                modifiers: 128,
                ..press
            },
        ] {
            assert!(!accepts(malformed, size, true, true));
        }
    }

    #[test]
    fn texture_retiring_sessions_hold_a_bounded_per_worker_budget() {
        for _ in 0..64 {
            let mut permits: Vec<_> = (0..32).map(|_| CapturePermit::acquire().unwrap()).collect();
            assert!(CapturePermit::acquire().is_none());
            permits.pop();
            permits.push(CapturePermit::acquire().unwrap());
            assert!(CapturePermit::acquire().is_none());
        }
    }

    #[test]
    fn texture_lifetime_hidden_stream_releases_only_closed_mappings() {
        use super::capture_policy::{Binding, Handoff};
        use std::{cell::Cell, rc::Rc, time::Instant};

        let now = Instant::now();
        let mut handoff = Handoff::default();
        let pause = |(key, closed): &mut (EditorStream, Rc<Cell<bool>>)| (*key, closed.get());
        for id in 1..=64 {
            let key = EditorStream {
                nonce: [id; 16],
                width: 800,
                height: 600,
            };
            assert_eq!(handoff.select(now, key, true, None), Binding::Start);
            let channel = Rc::new(Cell::new(false));
            let mapping = Rc::downgrade(&channel);
            let mut capture = Some((key, channel.clone()));
            handoff.ready();

            // Minimize with the original desktop channel still open.
            handoff.hide();
            suspend_capture(&mut capture, &mut handoff, pause);
            assert_eq!(mapping.strong_count(), 2);
            let current = capture.as_mut().map(pause);
            assert_eq!(handoff.select(now, key, true, current), Binding::Use);

            // The writer might exit before the next hidden refresh or
            // still be finishing a readback when the popup lets go.
            channel.set(true);
            let writer = (id % 2 == 0).then_some(channel);
            handoff.hide();
            suspend_capture(&mut capture, &mut handoff, pause);
            assert!(capture.is_none());
            suspend_capture(&mut capture, &mut handoff, |_| panic!("Already retired"));
            assert_eq!(mapping.strong_count(), usize::from(writer.is_some()));
            drop(writer);
            assert!(mapping.upgrade().is_none());
            assert_eq!(handoff.select(now, key, true, None), Binding::Wait);
        }
    }

    fn studio_window() -> WINDOWINFO {
        WINDOWINFO {
            dwStyle: WS_VISIBLE,
            rcClient: RECT {
                left: -1500,
                top: 40,
                right: -500,
                bottom: 840,
            },
            ..Default::default()
        }
    }

    fn surface() -> EditorSurface {
        EditorSurface {
            x: 100,
            y: 75,
            width: 600,
            height: 500,
            visible: true,
            scroll_x: 0,
            scroll_y: 0,
            occlusions: Default::default(),
            stream: None,
            scale: 1.5,
        }
    }

    #[test]
    fn direct_order_uses_the_studio_predecessor_and_checks_the_result() {
        use std::ptr::null_mut;
        let studio = 1usize as HWND;
        let root = 2usize as HWND;
        let other = 3usize as HWND;
        let ordinary = |_: HWND| Some(0);
        let stack = |w| if w == studio { other } else { null_mut() };
        assert_eq!(order(studio, root, stack, ordinary), Order::After(other));
        // A successful call with unchanged order is still a miss.
        assert_ne!(order(studio, root, stack, ordinary), Order::Above);
        assert_eq!(order(studio, root, |_| root, ordinary), Order::Above);
        let existing = |w| if w == studio { other } else { root };
        assert_eq!(order(studio, root, existing, ordinary), Order::Above);
        assert_eq!(
            order(studio, root, |_| null_mut(), ordinary),
            Order::After(HWND_TOP)
        );
        assert_eq!(
            order(studio, root, stack, |_| Some(WS_EX_TOPMOST)),
            Order::After(HWND_TOP)
        );
        assert_eq!(order(studio, root, stack, |_| None), Order::Retry);
        let calls = std::cell::Cell::new(0);
        let changing = |w| {
            if w == studio && calls.replace(1) == 0 {
                other
            } else {
                null_mut()
            }
        };
        assert_eq!(order(studio, root, changing, ordinary), Order::Retry);
    }

    #[test]
    fn direct_hit_testing_is_specific_to_juce_and_requires_a_tool_window() {
        let matches = |s: &str| juce(&s.encode_utf16().collect::<Vec<_>>());
        assert!(matches("JUCE_1a2d4ccf7ad"));
        for name in ["", "JUCE", "JUCE_", "JUCE_123_popup", "OTHER_1a2d4ccf7ad"] {
            assert!(!matches(name));
        }
        let flags = direct_style(WS_EX_APPWINDOW | WS_EX_NOACTIVATE);
        assert_eq!(flags, WS_EX_TOOLWINDOW);
        assert!(!isolated(false, flags));
    }

    #[test]
    fn direct_region_rounds_inward_and_subtracts_every_touched_overlay_pixel() {
        let size = (1920, 1329);
        let pixels = FramePixels::new(size, (1280, 886)).unwrap();
        let viewport = (0, 0, 1872, 1085);
        assert_eq!(pixels.region(viewport, false, 0), (0, 0, 1248, 723));
        assert_eq!(
            pixels.region((1, 2, 1871, 1085), false, 0),
            (1, 2, 1247, 723)
        );
        assert_eq!(
            pixels.region((1, 2, 1871, 1085), true, 0),
            (0, 1, 1248, 724)
        );
        assert_eq!(pixels.region((1, 1, 2, 2), false, 0), (1, 1, 1, 1));
        assert_eq!(pixels.region((1, 1, 2, 2), true, 0), (0, 0, 2, 2));
        let native = FramePixels::new(size, size).unwrap();
        assert_eq!(native.region(viewport, false, 0), viewport);
        assert_eq!(native.region(viewport, true, 0), viewport);
        assert!(FramePixels::new(size, (0, 886)).is_none());
        assert!(FramePixels::new((1280, 885), (1280, 886)).is_none());
    }

    #[test]
    fn direct_region_quantized_scroll_stays_within_studio_at_144_dpi() {
        let size = (1920, 1329);
        let pixels = FramePixels::new(size, (1280, 886)).unwrap();
        let mut s = EditorSurface {
            x: 9,
            y: 150,
            width: 1872,
            height: 1085,
            ..surface()
        };
        let mut studio = WINDOWINFO::default();
        studio.dwStyle = WS_VISIBLE;
        studio.rcClient = RECT {
            left: 20,
            top: 20,
            right: 1930,
            bottom: 1320,
        };
        // Model the observed independent rounding of origin and extent.
        let scale = |p| (3 * p + 1) / 2;
        let mut retried = false;
        for sx in 0..=48 {
            s.scroll_x = sx;
            for sy in 0..=244 {
                s.scroll_y = sy;
                let requested = viewport(s, plan(s, true, Some(&studio)), size).unwrap();
                for dx in -1..=1 {
                    for dy in -1..=1 {
                        let actual = (29 - sx as i32 + dx, 170 - sy as i32 + dy);
                        let view = pixels.rebase(requested, actual).unwrap();
                        let safe = |guard| {
                            let (l, t, r, b) = pixels.region(view.bounds, false, guard);
                            let x = actual.0 + scale(l);
                            let y = actual.1 + scale(t);
                            x >= 29
                                && y >= 170
                                && x + scale(r - l) <= 1901
                                && y + scale(b - t) <= 1255
                                && r > l
                                && b > t
                        };
                        if !safe(0) {
                            retried = true;
                            assert!(safe(1));
                        }
                    }
                }
            }
        }
        assert!(retried);
    }

    #[test]
    fn direct_region_rebases_holes_before_clamping_and_bounds_origin_error() {
        use velto_protocol::editor_surface::Occlusion;
        let mut s = surface();
        s.occlusions
            .push(Occlusion {
                left: 110,
                top: 85,
                right: 120,
                bottom: 95,
            })
            .unwrap();
        let request = Viewport {
            origin: (-8, -42),
            bounds: (0, 0, 600, 500),
        };
        let pixels = FramePixels::new((1920, 1329), (1280, 886)).unwrap();
        let view = pixels.rebase(request, (-7, -43)).unwrap();
        assert_eq!(view.bounds, (-1, 1, 599, 501));
        let hole = s.client_occlusions(view.bounds).next().unwrap();
        assert_eq!(hole, (9, 11, 19, 21));
        assert_eq!(pixels.region(hole, true, 1), (5, 6, 14, 15));
        assert_eq!(pixels.region(view.bounds, false, 1), (1, 2, 398, 333));
        assert!(pixels.rebase(request, (-6, -42)).is_none());
        assert!(pixels.rebase(request, (-8, -44)).is_none());
        assert!(pixels.rebase(request, (i32::MAX, -42)).is_none());
        let exact = FramePixels::new((600, 500), (600, 500)).unwrap();
        assert!(exact.rebase(request, (-7, -42)).is_none());
        assert_eq!(exact.rebase(request, request.origin), Some(request));
    }

    #[test]
    fn direct_region_tracks_scroll_negative_monitor_and_clipped_menu_edges() {
        use velto_protocol::editor_surface::Occlusion;
        let mut s = surface();
        s.scroll_x = 400;
        s.scroll_y = 250;
        s.occlusions
            .push(Occlusion {
                left: 190,
                top: 110,
                right: 700,
                bottom: 575,
            })
            .unwrap();
        let mut studio = WINDOWINFO::default();
        studio.dwStyle = WS_VISIBLE;
        studio.rcClient = RECT {
            left: -1500,
            top: 40,
            right: -1000,
            bottom: 430,
        };
        let p = plan(s, true, Some(&studio));
        let view = viewport(s, p, (1920, 520)).unwrap();
        assert_eq!(view.origin, (-1800, -135));
        assert_eq!(view.bounds, (400, 250, 800, 520));
        assert_eq!(
            s.client_occlusions(view.bounds).collect::<Vec<_>>(),
            [(490, 285, 800, 520)]
        );
        let pixels = FramePixels::new((1920, 520), (1280, 347)).unwrap();
        assert_eq!(pixels.region(view.bounds, false, 0), (267, 167, 533, 347));
        assert_eq!(
            s.client_occlusions(view.bounds)
                .map(|hole| pixels.region(hole, true, 0))
                .collect::<Vec<_>>(),
            [(326, 190, 534, 347)]
        );
        assert!(viewport(s, p, (400, 520)).is_none());
        assert!(viewport(s, Plan::Hide, (1920, 960)).is_none());
        studio.rcClient.left = i32::MIN;
        assert!(viewport(s, plan(s, true, Some(&studio)), (1920, 960)).is_none());
    }

    #[test]
    fn scale_negotiation_retries_only_on_zoom_or_dpi_change() {
        use ScaleStatus::*;
        let mut calls = Vec::new();
        let mut last = None;
        for (dpi, zoom, expected) in [
            (144, 1.25, Applied),
            (144, 1.25, Applied),
            (192, 1.25, Unsupported),
            (192, 1.25, Unsupported),
            (192, 0.75, Error),
            (192, 0.75, Error),
            (96, 1.0, Applied),
        ] {
            let actual = Negotiation::update(last, dpi, zoom, |d, z| {
                calls.push((d, z));
                expected
            });
            assert_eq!(actual.status, expected);
            last = Some(actual);
        }
        assert_eq!(calls, [(144, 1.25), (192, 1.25), (192, 0.75), (96, 1.0)]);
    }

    #[test]
    fn editor_reuse_detaches_without_revealing_even_a_maximized_window() {
        for cmd in [SW_HIDE, SW_SHOWNOACTIVATE, SW_SHOWMAXIMIZED] {
            assert_eq!(Detach::Close.show_command(cmd as u32), SW_HIDE as u32);
            assert_eq!(
                Detach::Restore.show_command(cmd as u32),
                if cmd == SW_SHOWMAXIMIZED {
                    SW_SHOWMAXIMIZED as u32
                } else {
                    SW_SHOWNOACTIVATE as u32
                }
            );
        }
    }

    #[test]
    fn editor_surface_preserves_vendor_children_and_restores_frame_chrome() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            WS_CHILD, WS_CLIPSIBLINGS, WS_THICKFRAME,
        };
        for style in [WS_OVERLAPPEDWINDOW, WS_OVERLAPPEDWINDOW & !WS_THICKFRAME] {
            let original = style | WS_CLIPSIBLINGS;
            let (restore, popup) = styles(original | WS_VISIBLE | WS_MAXIMIZE);
            assert_eq!(restore, original);
            assert_eq!(popup, WS_POPUP | WS_CLIPCHILDREN | WS_CLIPSIBLINGS);
            assert_eq!(popup & WS_CHILD, 0);
        }
    }

    #[test]
    fn editor_surface_capture_source_must_remain_unowned_and_out_of_the_shell() {
        use windows_sys::Win32::UI::WindowsAndMessaging::WS_EX_ACCEPTFILES;
        let original = WS_EX_ACCEPTFILES | WS_EX_APPWINDOW;
        let capture = capture_style(original);
        assert_eq!(
            capture,
            WS_EX_ACCEPTFILES | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW
        );
        assert!(isolated(false, capture));
        assert!(!isolated(true, capture)); // Even the verified studio joins input queues.
        assert!(!isolated(false, original));
        assert!(!isolated(false, capture | WS_EX_APPWINDOW));
        assert!(!isolated(false, capture & !WS_EX_NOACTIVATE));
        assert!(!isolated(false, capture & !WS_EX_TOOLWINDOW));
        assert_eq!(capture_style(capture), capture);
    }

    #[test]
    fn editor_surface_requires_the_verified_studio_class_and_caption() {
        let wide = |s: &str| s.encode_utf16().collect::<Vec<_>>();
        let class = wide("Window Class");
        let title = wide("Velto · GUI");
        assert!(studio(37, 37, &class, &title));
        assert!(!studio(37, 38, &class, &title));
        assert!(!studio(0, 0, &class, &title));
        assert!(!studio(37, 37, &wide("Velto.VST3.Frame"), &title));
        assert!(!studio(37, 37, &class, &wide("Velto  /  Browser")));
    }

    #[test]
    fn editor_surface_tracks_physical_client_pixels_and_clips_on_resize() {
        let mut owner = studio_window();
        let s = surface();
        assert_eq!(
            plan(s, true, Some(&owner)),
            Plan::Show {
                x: -1400,
                y: 115,
                width: 600,
                height: 500
            }
        );
        owner.rcClient = RECT {
            left: 50,
            top: 10,
            right: 650,
            bottom: 385,
        };
        assert_eq!(
            plan(s, true, Some(&owner)),
            Plan::Show {
                x: 150,
                y: 85,
                width: 500,
                height: 300
            }
        );
        owner.rcClient.right = 150;
        assert_eq!(plan(s, true, Some(&owner)), Plan::Hide);
        owner.rcClient.left = i32::MAX;
        assert_eq!(plan(s, true, Some(&owner)), Plan::Hide);
    }

    #[test]
    fn editor_surface_hides_for_minimize_or_modal_and_revokes_stale_windows() {
        let mut owner = studio_window();
        let s = surface();
        for style in [0, WS_VISIBLE | WS_MINIMIZE, WS_VISIBLE | WS_DISABLED] {
            owner.dwStyle = style;
            assert_eq!(plan(s, true, Some(&owner)), Plan::Hide);
        }
        owner.dwStyle = WS_VISIBLE;
        assert_eq!(
            plan(
                EditorSurface {
                    visible: false,
                    ..s
                },
                true,
                Some(&owner)
            ),
            Plan::Hide
        );
        assert!(matches!(plan(s, true, Some(&owner)), Plan::Show { .. }));
        assert_eq!(plan(s, true, None), Plan::Restore);
        assert_eq!(plan(s, false, Some(&owner)), Plan::Forget);
        assert_eq!(plan(s, false, None), Plan::Forget);
    }
}

#[path = "capture_policy.rs"]
pub(super) mod capture_policy;
