//! Placement of a worker-owned editor inside the verified desktop's client area.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Coordinates and sizes are physical pixels relative to the main client area.
/// A hidden surface keeps the view alive. A null surface restores its own frame.
#[derive(Debug, Copy, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EditorSurface {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub visible: bool,
    /// Wrapper zoom factor. The rectangle already includes desktop DPI scaling.
    pub scale: f32,
}

impl EditorSurface {
    /// Bound the complete rectangle before converting it to native coordinates.
    /// The worker also clips it against the live desktop client area.
    pub fn is_valid(&self) -> bool {
        let fits = |origin: i32, size: u32| {
            origin >= 0 && i64::from(origin) + i64::from(size) <= i64::from(u16::MAX)
        };
        fits(self.x, self.width)
            && fits(self.y, self.height)
            && (!self.visible || (self.width > 0 && self.height > 0))
            && (0.25..=8.0).contains(&self.scale)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_has_no_window_or_process_authority() {
        let surface = EditorSurface {
            x: 80,
            y: 100,
            width: 640,
            height: 480,
            visible: true,
            scale: 1.5,
        };
        let mut value = serde_json::to_value(surface).unwrap();
        assert_eq!(
            serde_json::from_value::<EditorSurface>(value.clone()).unwrap(),
            surface
        );
        for field in ["pid", "desktop_pid", "hwnd", "parent", "owner", "focus"] {
            value[field] = 1.into();
            assert!(serde_json::from_value::<EditorSurface>(value.clone()).is_err());
            value.as_object_mut().unwrap().remove(field);
        }
    }

    #[test]
    fn only_hidden_surfaces_can_be_empty_and_both_edges_are_bounded() {
        let mut surface = EditorSurface {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
            visible: false,
            scale: 1.0,
        };
        assert!(surface.is_valid());
        surface.visible = true;
        assert!(!surface.is_valid());
        surface.width = 65535;
        assert!(!surface.is_valid());
        surface.height = 1;
        assert!(surface.is_valid());
        assert!(!EditorSurface { x: 1, ..surface }.is_valid());
        assert!(!EditorSurface { x: -1, ..surface }.is_valid());
        assert!(
            !EditorSurface {
                y: i32::MAX,
                height: u32::MAX,
                ..surface
            }
            .is_valid()
        );
        for scale in [f32::NAN, f32::INFINITY, 0.0, 0.24, 8.01] {
            assert!(!EditorSurface { scale, ..surface }.is_valid());
        }
    }
}
