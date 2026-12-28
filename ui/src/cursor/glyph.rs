//! Cursor artwork in a 24-unit square, shared by the editor and the OS cursor.
use super::Kind;
use egui::{CustomCursorImage, pos2};
use serde::{Deserialize, Serialize};

pub(super) type Line = [u8; 4];
pub(super) const LIMIT: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Glyph {
    pub hotspot: [u8; 2],
    pub lines: Vec<Line>,
}

impl Kind {
    #[rustfmt::skip]
    pub(super) fn builtin(self) -> Glyph {
        use Kind::*;
        let (hotspot, lines): (_, &[Line]) = match self {
            Select => ([3, 3], &[
                [3,3,5,19], [5,19,9,14], [9,14,14,21], [14,21,17,19],
                [17,19,12,12], [12,12,19,11], [19,11,3,3],
            ]),
            Pencil => ([3, 21], &[
                [3,21,4,16], [4,16,17,3], [17,3,21,7], [21,7,8,20],
                [8,20,3,21], [14,6,18,10], [4,16,8,20],
            ]),
            Eraser => ([9, 20], &[
                [9,20,3,14], [3,14,14,3], [14,3,21,10], [21,10,11,20],
                [9,20,21,20], [8,9,15,16],
            ]),
            Scissors => ([12, 11], &[
                [3,3,16,15], [21,3,8,15],
                [5,14,8,15], [8,15,9,18], [9,18,7,21], [7,21,4,20],
                [4,20,3,17], [3,17,5,14], [19,14,16,15], [16,15,15,18],
                [15,18,17,21], [17,21,20,20], [20,20,21,17], [21,17,19,14],
            ]),
            Move => ([12, 12], &[
                [3,12,21,12], [12,3,12,21], [3,12,6,9], [3,12,6,15],
                [21,12,18,9], [21,12,18,15], [12,3,9,6], [12,3,15,6],
                [12,21,9,18], [12,21,15,18],
            ]),
            Stretch => ([12, 12], &[
                [3,12,21,12], [3,12,7,8], [3,12,7,16], [21,12,17,8],
                [21,12,17,16], [12,5,12,19],
            ]),
            Copy => ([3, 3], &[
                [3,3,15,3], [3,3,3,15], [3,15,5,15], [15,3,15,5],
                [9,9,21,9], [21,9,21,21], [21,21,9,21], [9,21,9,9],
                [12,15,18,15], [15,12,15,18],
            ]),
            Velocity => ([12, 12], &[
                [12,3,12,21], [12,3,8,7], [12,3,16,7], [12,21,8,17],
                [12,21,16,17], [6,12,18,12],
            ]),
            Curve => ([12, 12], &[
                [3,19,7,18], [7,18,10,16], [10,16,14,8], [14,8,17,6],
                [17,6,21,5], [3,17,3,21], [21,3,21,7], [10,12,14,12],
            ]),
            Audition => ([3, 12], &[
                [3,9,7,9], [7,9,12,4], [12,4,12,20], [12,20,7,15],
                [7,15,3,15], [3,15,3,9], [16,9,17,12], [17,12,16,15],
                [19,6,21,10], [21,10,21,14], [21,14,19,18],
            ]),
            Forbidden => ([12, 12], &[
                [8,4,12,3], [12,3,16,4], [16,4,20,8], [20,8,21,12],
                [21,12,20,16], [20,16,16,20], [16,20,12,21], [12,21,8,20],
                [8,20,4,16], [4,16,3,12], [3,12,4,8], [4,8,8,4], [6,6,18,18],
            ]),
        };
        Glyph { hotspot, lines: lines.to_vec() }
    }
}

impl Glyph {
    pub fn valid(&self) -> bool {
        (1..=LIMIT).contains(&self.lines.len())
            && self.lines.iter().flatten().all(|&v| v <= 24)
            && self.hotspot.iter().all(|&v| v <= 24)
    }

    // Distance to the closest stroke gives a continuous outline at joins and crossings.
    // Blend once per pixel so opacity stays uniform there. Winit expects straight RGBA.
    pub fn image(&self, side: u16, rgb: [u8; 3], opacity: u8) -> CustomCursorImage {
        let scale = f32::from(side) / 24.;
        let [r, g, b] = rgb.map(u16::from);
        let edge = if 3 * r + 6 * g + b > 1280 { 0. } else { 255. };
        let mut distance = vec![f32::INFINITY; usize::from(side).pow(2)];
        let width = (scale * 0.95).max(0.75);
        let outline = width + scale.max(1.);
        for &[x, y, u, v] in &self.lines {
            let a = pos2(x as f32 * scale, y as f32 * scale);
            let b = pos2(u as f32 * scale, v as f32 * scale);
            let d = b - a;
            let length_sq = d.length_sq().max(f32::EPSILON);
            let range = |a: f32, b: f32| {
                (a.min(b) - outline - 1.) as u16..((a.max(b) + outline + 1.) as u16).min(side)
            };
            for y in range(a.y, b.y) {
                for x in range(a.x, b.x) {
                    let p = pos2(x as f32 + 0.5, y as f32 + 0.5);
                    let t = ((p - a).dot(d) / length_sq).clamp(0., 1.);
                    let slot = &mut distance[usize::from(y * side + x)];
                    *slot = slot.min(p.distance(a + d * t));
                }
            }
        }
        let mut rgba = Vec::with_capacity(distance.len() * 4);
        for dist in distance {
            let ink = (width + 0.5 - dist).clamp(0., 1.);
            let alpha = (outline + 0.5 - dist).clamp(0., 1.) * f32::from(opacity) / 100.;
            rgba.extend(rgb.map(|c| (edge + (f32::from(c) - edge) * ink).round() as u8));
            rgba.push((alpha * 255.).round() as u8);
        }
        CustomCursorImage {
            rgba: rgba.into(),
            size: [side; 2],
            hotspot: self
                .hotspot
                .map(|v| ((v as f32 * scale).round() as u16).min(side - 1)),
        }
    }
}
