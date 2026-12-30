//! Placement of a worker-owned editor inside the verified desktop's client area.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const MAX_OCCLUSIONS: usize = 8;

/// Half-open edges in physical pixels, relative to the studio client origin.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Occlusion {
    pub left: u16,
    pub top: u16,
    pub right: u16,
    pub bottom: u16,
}

/// Keep placements copyable and bound the list even during decoding.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct Occlusions {
    rects: [Occlusion; MAX_OCCLUSIONS],
    len: u8,
}

impl Occlusions {
    pub const EMPTY: Self = Self {
        rects: [Occlusion {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        }; MAX_OCCLUSIONS],
        len: 0,
    };

    pub fn as_slice(&self) -> &[Occlusion] {
        &self.rects[..usize::from(self.len)]
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn push(&mut self, rect: Occlusion) -> Result<(), &'static str> {
        if rect.left >= rect.right || rect.top >= rect.bottom {
            return Err("Empty editor occlusion.");
        }
        let slot = self
            .rects
            .get_mut(usize::from(self.len))
            .ok_or("Too many editor occlusions.")?;
        *slot = rect;
        self.len += 1;
        Ok(())
    }
}

impl Default for Occlusions {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl Serialize for Occlusions {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.as_slice().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Occlusions {
    fn deserialize<D: serde::Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        struct Rectangles;
        impl<'de> serde::de::Visitor<'de> for Rectangles {
            type Value = Occlusions;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "at most {MAX_OCCLUSIONS} editor occlusions")
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> Result<Self::Value, A::Error> {
                let mut rects = Occlusions::EMPTY;
                while let Some(rect) = seq.next_element()? {
                    rects.push(rect).map_err(serde::de::Error::custom)?;
                }
                Ok(rects)
            }
        }
        decoder.deserialize_seq(Rectangles)
    }
}

/// A fresh, desktop-created local section. Never persisted or sent to other clients.
/// The nonce identifies exactly one editor lifetime and one client size.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EditorStream {
    pub nonce: [u8; 16],
    pub width: u32,
    pub height: u32,
}

impl EditorStream {
    pub fn valid(self) -> bool {
        self.nonce != [0; 16]
            && (1..=MAX_CLIENT).contains(&self.width)
            && (1..=MAX_CLIENT).contains(&self.height)
            && self.width * self.height <= 16 * 1024 * 1024
    }
}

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
    /// Origin of this viewport in the full native client, in physical pixels.
    #[serde(default)]
    pub scroll_x: u32,
    #[serde(default)]
    pub scroll_y: u32,
    /// Wrapper zoom factor. The rectangle already includes desktop DPI scaling.
    pub scale: f32,
    /// Exclude these rectangles from input. The desktop composites its own layers.
    #[serde(default, skip_serializing_if = "Occlusions::is_empty")]
    #[schemars(with = "Vec<Occlusion>", length(max = MAX_OCCLUSIONS))]
    pub occlusions: Occlusions,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream: Option<EditorStream>,
}

impl EditorSurface {
    /// Only the final desktop pass can bind a visible slot to its private mailbox.
    pub fn ready_for_worker(&self) -> bool {
        self.is_valid() && (!self.visible || self.stream.is_some())
    }

    /// Bound the complete rectangle before converting it to native coordinates.
    /// The worker also clips it against the live desktop client area.
    pub fn is_valid(&self) -> bool {
        let fits = |origin: i32, size: u32| {
            origin >= 0 && i64::from(origin) + i64::from(size) <= i64::from(u16::MAX)
        };
        self.stream.is_none_or(EditorStream::valid)
            && fits(self.x, self.width)
            && fits(self.y, self.height)
            && self.scroll_x <= MAX_CLIENT
            && self.scroll_y <= MAX_CLIENT
            && (!self.visible || (self.width > 0 && self.height > 0))
            && (0.25..=8.0).contains(&self.scale)
            && self.occlusions.as_slice().iter().all(|rect| {
                self.visible
                    && i32::from(rect.left) >= self.x
                    && i32::from(rect.top) >= self.y
                    && i32::from(rect.right) <= self.x + self.width as i32
                    && i32::from(rect.bottom) <= self.y + self.height as i32
            })
    }

    /// Map a validated placement into the live editor client. The worker may
    /// have clamped both the viewport size and scroll since the desktop drew it.
    pub fn client_occlusions(
        &self,
        clip: (i32, i32, i32, i32),
    ) -> impl Iterator<Item = (i32, i32, i32, i32)> + '_ {
        let (left, top, right, bottom) = clip;
        self.occlusions.as_slice().iter().filter_map(move |rect| {
            let x = |edge| left.saturating_add(i32::from(edge).saturating_sub(self.x));
            let y = |edge| top.saturating_add(i32::from(edge).saturating_sub(self.y));
            let l = x(rect.left).max(left);
            let t = y(rect.top).max(top);
            let r = x(rect.right).min(right);
            let b = y(rect.bottom).min(bottom);
            (l < r && t < b).then_some((l, t, r, b))
        })
    }
}

const MAX_CLIENT: u32 = 16_384;

/// The result of negotiating a content scale, independent of placement success.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScaleStatus {
    Unrequested,
    Applied,
    Unsupported,
    Error,
}

/// A live worker observation. Width and height describe the entire client in
/// physical pixels, before clipping. Scale is the requested Wrapper zoom.
#[derive(Debug, Copy, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EditorMetrics {
    pub width: u32,
    pub height: u32,
    pub dpi: u32,
    pub scale: f32,
    pub scale_status: ScaleStatus,
}

impl EditorMetrics {
    pub fn is_valid(&self) -> bool {
        (1..=MAX_CLIENT).contains(&self.width)
            && (1..=MAX_CLIENT).contains(&self.height)
            && (1..=u32::from(u16::MAX)).contains(&self.dpi)
            && (0.25..=8.0).contains(&self.scale)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn texture_stream_requires_a_nonzero_nonce_and_a_bounded_client() {
        let good = EditorStream {
            nonce: [1; 16],
            width: 3840,
            height: 2160,
        };
        let surface = EditorSurface {
            stream: Some(good),
            ..covered()
        };
        assert!(surface.ready_for_worker());
        assert!(!covered().ready_for_worker());
        assert_eq!(
            serde_json::from_value::<EditorSurface>(json!(surface)).unwrap(),
            surface
        );
        for bad in [
            EditorStream {
                nonce: [0; 16],
                ..good
            },
            EditorStream { width: 0, ..good },
            EditorStream {
                height: u32::MAX,
                ..good
            },
            EditorStream {
                width: 8192,
                ..good
            },
        ] {
            assert!(
                !EditorSurface {
                    stream: Some(bad),
                    ..surface
                }
                .is_valid()
            );
        }
    }

    fn covered() -> EditorSurface {
        serde_json::from_value(json!({
            "x": 120, "y": 60, "width": 300, "height": 180, "visible": true,
            "scroll_x": 500, "scroll_y": 160, "scale": 1.5,
            "occlusions": [
                {"left": 120, "top": 60, "right": 180, "bottom": 130},
                {"left": 165, "top": 100, "right": 240, "bottom": 160},
                {"left": 380, "top": 190, "right": 420, "bottom": 240}
            ]
        }))
        .unwrap()
    }

    #[test]
    fn occlusions_are_bounded_on_the_wire_and_confined_to_the_visible_surface() {
        let surface = covered();
        assert!(surface.is_valid());
        let mut value = serde_json::to_value(surface).unwrap();
        assert_eq!(
            serde_json::from_value::<EditorSurface>(value.clone()).unwrap(),
            surface
        );
        assert!(
            !EditorSurface {
                visible: false,
                ..surface
            }
            .is_valid()
        );
        assert!(!EditorSurface { x: 121, ..surface }.is_valid());
        assert!(!EditorSurface { y: 61, ..surface }.is_valid());
        assert!(
            !EditorSurface {
                width: 299,
                ..surface
            }
            .is_valid()
        );
        assert!(
            !EditorSurface {
                height: 179,
                ..surface
            }
            .is_valid()
        );
        let first = value["occlusions"][0].clone();
        for (key, invalid) in [
            ("left", -1),
            ("bottom", 65536),
            ("right", 120),
            ("bottom", 59),
            ("hwnd", 10),
        ] {
            let mut rect = first.clone();
            rect[key] = invalid.into();
            value["occlusions"] = json!([rect]);
            assert!(
                serde_json::from_value::<EditorSurface>(value.clone()).is_err(),
                "{key}"
            );
        }
        value["occlusions"] = json!(vec![first.clone(); MAX_OCCLUSIONS]);
        let full = serde_json::from_value::<EditorSurface>(value.clone()).unwrap();
        assert_eq!(full.occlusions.as_slice().len(), MAX_OCCLUSIONS);
        value["occlusions"].as_array_mut().unwrap().push(first);
        assert!(serde_json::from_value::<EditorSurface>(value).is_err());
    }

    #[test]
    fn occlusions_follow_actual_scroll_and_shrink_with_the_live_client() {
        let surface = covered();
        let holes = |clip| surface.client_occlusions(clip).collect::<Vec<_>>();
        assert_eq!(
            holes((500, 160, 800, 340)),
            [
                (500, 160, 560, 230),
                (545, 200, 620, 260),
                (760, 290, 800, 340)
            ]
        );
        // The new editor is smaller and can no longer scroll to (500, 160).
        assert_eq!(
            holes((15, 0, 100, 65)),
            [(15, 0, 75, 65), (60, 40, 100, 65)]
        );
        assert!(holes((40, 10, 40, 80)).is_empty());
        let clear = EditorSurface {
            occlusions: Occlusions::EMPTY,
            stream: None,
            ..surface
        };
        assert_ne!(clear, surface);
        assert!(
            clear
                .client_occlusions((500, 160, 800, 340))
                .next()
                .is_none()
        );
        assert!(
            serde_json::to_value(clear)
                .unwrap()
                .get("occlusions")
                .is_none()
        );
    }

    #[test]
    fn surface_has_no_window_or_process_authority() {
        let surface = EditorSurface {
            x: 80,
            y: 100,
            width: 640,
            height: 480,
            visible: true,
            scroll_x: 73,
            scroll_y: 49,
            scale: 1.5,
            occlusions: Occlusions::EMPTY,
            stream: None,
        };
        let mut value = serde_json::to_value(surface).unwrap();
        assert_eq!(
            serde_json::from_value::<EditorSurface>(value.clone()).unwrap(),
            surface
        );
        assert!(
            !EditorSurface {
                scroll_y: u32::MAX,
                ..surface
            }
            .is_valid()
        );
        let mut legacy = value.clone();
        for key in ["scroll_x", "scroll_y"] {
            legacy.as_object_mut().unwrap().remove(key);
        }
        let parsed: EditorSurface = serde_json::from_value(legacy).unwrap();
        assert_eq!((parsed.scroll_x, parsed.scroll_y), (0, 0));
        for field in ["pid", "desktop_pid", "hwnd", "parent", "owner", "focus"] {
            value[field] = 1.into();
            assert!(serde_json::from_value::<EditorSurface>(value.clone()).is_err());
            value.as_object_mut().unwrap().remove(field);
        }
    }

    #[test]
    fn client_metrics_are_bounded_independently_of_the_visible_surface() {
        let m = EditorMetrics {
            width: 1252,
            height: 730,
            dpi: 144,
            scale: 1.25,
            scale_status: ScaleStatus::Unsupported,
        };
        assert!(m.is_valid());
        assert_eq!(
            serde_json::to_value(m).unwrap()["scale_status"],
            "unsupported"
        );
        assert!(!EditorMetrics { width: 0, ..m }.is_valid());
        assert!(
            !EditorMetrics {
                height: MAX_CLIENT + 1,
                ..m
            }
            .is_valid()
        );
        assert!(!EditorMetrics { dpi: 0, ..m }.is_valid());
        assert!(
            !EditorMetrics {
                scale: f32::NAN,
                ..m
            }
            .is_valid()
        );
    }

    #[test]
    fn only_hidden_surfaces_can_be_empty_and_both_edges_are_bounded() {
        let mut surface = EditorSurface {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
            visible: false,
            scroll_x: 0,
            scroll_y: 0,
            scale: 1.0,
            occlusions: Occlusions::EMPTY,
            stream: None,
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
