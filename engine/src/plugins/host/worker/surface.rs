//! Placement policy, shared with the silent worker tests. No Win32 calls.
use velto_protocol::editor_surface::{EditorStream, EditorSurface, ScaleStatus};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SW_HIDE, SW_SHOWMAXIMIZED, SW_SHOWNOACTIVATE, WINDOWINFO, WS_CLIPCHILDREN, WS_DISABLED,
    WS_MAXIMIZE, WS_MINIMIZE, WS_OVERLAPPEDWINDOW, WS_POPUP, WS_VISIBLE,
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

pub(super) fn studio(expected: u32, actual: u32, class: &[u16], title: &[u16]) -> bool {
    // winit's default class is shared by the studio and detached viewports.
    expected != 0
        && actual == expected
        && class.iter().copied().eq("Window Class".encode_utf16())
        && crate::desktop_focus::studio_title(title)
}

#[derive(Debug, PartialEq, Eq)]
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

/// Static editors need not emit duplicate frames. A capture that never
/// starts, or stops advancing through repeated interactions, cannot be trusted
/// to show the result of a gesture. Time spent on hidden tabs does not count.
#[derive(Default)]
pub(super) struct FrameWatch {
    last: u64,
    waiting: Option<std::time::Instant>,
    repeated: bool,
}

impl FrameWatch {
    pub(super) fn responsive(
        &mut self,
        now: std::time::Instant,
        sequence: u64,
        interacting: bool,
    ) -> bool {
        if self.last != sequence {
            self.last = sequence;
            self.waiting = None;
            self.repeated = false;
        }
        if sequence == 0 || interacting {
            if sequence != 0
                && !self.repeated
                && self
                    .waiting
                    .is_some_and(|t| now.duration_since(t) >= std::time::Duration::from_secs(3))
            {
                self.waiting = None;
            }
            self.repeated |= self.waiting.is_some();
            self.waiting.get_or_insert(now);
        }
        self.waiting.is_none_or(|since| {
            (sequence != 0 && !self.repeated)
                || now.duration_since(since) < std::time::Duration::from_secs(3)
        })
    }
}

// The test worker omits the native rack. Exercise its actual dispatcher
// against simulated child windows next to the transport admission tests.
#[cfg(test)]
#[path = "input_policy.rs"]
mod input_policy;

/// The transport carries semantic events only. A captured pointer may
/// leave the client, but a new gesture must begin inside its own editor.
pub(super) fn accepts(
    event: velto_local::editor::Input,
    [w, h]: [u32; 2],
    held: bool,
    focused: bool,
) -> bool {
    use velto_local::editor::Input;
    let Input {
        kind,
        code,
        modifiers,
        x,
        y,
    } = event;
    if modifiers & !(Input::SHIFT | Input::CTRL | Input::ALT) != 0 {
        return false;
    }
    let inside = (x as u32) < w && (y as u32) < h;
    match kind {
        Input::LEAVE => !held && code == 0,
        Input::MODIFIERS => focused && code == 0,
        Input::MOVE => code == 0 && (inside || held),
        Input::UP => held && code <= 2,
        Input::DOWN | Input::DOUBLE => inside && code <= 2,
        Input::WHEEL | Input::HORIZONTAL => inside && code != 0,
        Input::CHAR => focused && code >= 32,
        Input::KEY_DOWN | Input::KEY_UP => {
            focused
                && matches!(code,8|9|13|27|32..=40|45..=46|48..=57|65..=90|112..=135|186..=192|219..=222)
        }
        _ => false,
    }
}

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
