//! Placement policy, shared with the silent worker tests. No Win32 calls.
use velto_protocol::editor_surface::EditorSurface;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    WINDOWINFO, WS_CLIPCHILDREN, WS_DISABLED, WS_MAXIMIZE, WS_MINIMIZE, WS_OVERLAPPEDWINDOW,
    WS_POPUP, WS_VISIBLE,
};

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

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Foundation::RECT;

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
            scale: 1.5,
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
