//! Factory artwork uses an 18-point view box. User lines keep their 24-unit grid.
use super::Kind;
use egui::{CustomCursorImage, Pos2, pos2};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    sync::{LazyLock, OnceLock},
};

pub(super) const SIDE: f32 = 18.;
pub(super) const GRID: f32 = 24.;
pub(super) const LIMIT: usize = 64;
const WIDTH: f32 = 1.26;
const OUTLINE: f32 = (2.38 - WIDTH) / 2.;
const OUTLINE_ALPHA: f32 = 0.72;

pub(super) type Line = [u8; 4];

#[derive(Clone, Copy, Debug, Hash)]
pub(super) enum Orientation {
    Original,
    NwSe,
    NeSw,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Glyph {
    pub hotspot: [u8; 2],
    // Moving a hotspot alone must not quantize the factory artwork.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lines: Option<Vec<Line>>,
}

impl Glyph {
    pub fn valid(&self) -> bool {
        self.hotspot.iter().all(|&v| v <= 24)
            && self.lines.as_ref().is_none_or(|lines| {
                (1..=LIMIT).contains(&lines.len()) && lines.iter().flatten().all(|&v| v <= 24)
            })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Artwork {
    pub hotspot: [f32; 2],
    paths: Vec<Vec<[f32; 2]>>,
    #[serde(default)]
    thin: Vec<[f32; 2]>,
    #[serde(default)]
    rings: Vec<[f32; 3]>,
    #[serde(default)]
    dots: Vec<[f32; 3]>,
    #[serde(skip)]
    grid: OnceLock<Vec<Line>>,
}

impl Kind {
    pub(super) fn builtin(self) -> &'static Artwork {
        static BUILTINS: LazyLock<BTreeMap<Kind, Artwork>> = LazyLock::new(|| {
            serde_json::from_str(include_str!("../../../assets/cursors.json"))
                .expect("Invalid cursor artwork")
        });
        &BUILTINS[&self]
    }
}

// A round-ended stroke, a circular stroke, or a filled disc (a == b).
#[derive(Clone, Copy)]
pub(super) struct Stroke {
    pub a: Pos2,
    pub b: Pos2,
    pub ring: f32,
    pub width: f32,
}

impl Stroke {
    fn line([x, y]: [f32; 2], [u, v]: [f32; 2], width: f32) -> Self {
        Self {
            a: pos2(x, y),
            b: pos2(u, v),
            width,
            ring: 0.,
        }
    }
}

impl Artwork {
    pub fn hotspot(&self, asset: Option<&Glyph>) -> [f32; 2] {
        asset.map_or(self.hotspot, |g| {
            g.hotspot.map(|v| f32::from(v) * SIDE / GRID)
        })
    }

    pub fn strokes(&self, asset: Option<&Glyph>) -> impl Iterator<Item = Stroke> {
        let custom = asset.and_then(|g| g.lines.as_deref());
        let builtin = custom
            .is_none()
            .then_some(self)
            .into_iter()
            .flat_map(Self::factory_strokes);
        builtin.chain(custom.into_iter().flatten().map(|line| {
            let [x, y, u, v] = line.map(|v| f32::from(v) * SIDE / GRID);
            Stroke::line([x, y], [u, v], WIDTH)
        }))
    }

    fn factory_strokes(&self) -> impl Iterator<Item = Stroke> {
        let paths = self
            .paths
            .iter()
            .flat_map(|path| path.windows(2))
            .map(|p| Stroke::line(p[0], p[1], WIDTH));
        let thin = self.thin.windows(2).map(|p| Stroke::line(p[0], p[1], 0.84));
        let rings = self.rings.iter().map(|&[x, y, ring]| Stroke {
            ring,
            ..Stroke::line([x, y], [x, y], WIDTH)
        });
        let dots = self
            .dots
            .iter()
            .map(|&[x, y, r]| Stroke::line([x, y], [x, y], 2. * r));
        paths.chain(thin).chain(rings).chain(dots)
    }

    pub fn edit<'a>(&self, asset: &'a mut Option<Glyph>) -> &'a mut Glyph {
        asset.get_or_insert_with(|| Glyph {
            hotspot: self.hotspot.map(|v| (v * GRID / SIDE).round() as u8),
            lines: None,
        })
    }

    // Only an explicit line edit copies the grid approximation into the user's theme.
    pub fn grid_lines(&self) -> &[Line] {
        self.grid.get_or_init(|| self.quantize())
    }

    pub fn edit_lines<'a>(&self, asset: &'a mut Option<Glyph>) -> &'a mut Vec<Line> {
        self.edit(asset)
            .lines
            .get_or_insert_with(|| self.grid_lines().to_vec())
    }

    fn quantize(&self) -> Vec<Line> {
        let mut lines = Vec::new();
        for s in self.factory_strokes() {
            let mut add = |a: Pos2, b: Pos2| {
                let line = [a.x, a.y, b.x, b.y].map(|v| (v * GRID / SIDE).round() as u8);
                if line[..2] != line[2..] {
                    lines.push(line);
                }
            };
            if s.a != s.b {
                add(s.a, s.b);
            } else {
                let radius = if s.ring > 0. {
                    s.ring
                } else {
                    s.width / 2. - WIDTH / 2.
                };
                let at =
                    |i| s.a + egui::Vec2::angled(std::f32::consts::TAU * i as f32 / 16.) * radius;
                for i in 0..16 {
                    add(at(i), at(i + 1));
                }
            }
        }
        lines
    }

    // Take the union before compositing, so crossings never darken. Winit uses straight RGBA.
    pub fn image(
        &self,
        asset: Option<&Glyph>,
        side: u16,
        rgb: [u8; 3],
        opacity: u8,
        orientation: Orientation,
    ) -> CustomCursorImage {
        let center = pos2(SIDE / 2., SIDE / 2.);
        let hotspot = Pos2::from(self.hotspot(asset));
        let rotation = match orientation {
            Orientation::Original => None,
            Orientation::NwSe => Some(egui::emath::Rot2::from_angle(std::f32::consts::FRAC_PI_4)),
            Orientation::NeSw => Some(egui::emath::Rot2::from_angle(-std::f32::consts::FRAC_PI_4)),
        };
        // Rotate vector strokes before rasterization. Fit custom artwork and
        // its hotspot together if a corner would rotate outside the bitmap.
        let rotation = rotation.map(|rot| {
            let extent = self
                .strokes(asset)
                .flat_map(|s| [s.a, s.b])
                .chain([hotspot])
                .map(|p| (rot * (p - center)).abs().max_elem())
                .fold(SIDE / 2., f32::max);
            rot * (SIDE / 2. / extent)
        });
        let transform = |p: Pos2| rotation.map_or(p, |rot| center + rot * (p - center));
        let scale = f32::from(side) / SIDE;
        let [r, g, b] = rgb.map(u16::from);
        let edge = if 3 * r + 6 * g + b > 1280 { 0. } else { 255. };
        let mut distance = vec![f32::INFINITY; usize::from(side).pow(2)];
        for stroke in self.strokes(asset) {
            let a = transform(stroke.a) * scale;
            let b = transform(stroke.b) * scale;
            let d = b - a;
            let length_sq = d.length_sq().max(f32::EPSILON);
            let ring = stroke.ring * scale;
            let radius = stroke.width * scale / 2.;
            let extent = ring + radius + OUTLINE * scale + 1.;
            let range =
                |a: f32, b: f32| (a.min(b) - extent) as u16..((a.max(b) + extent) as u16).min(side);
            for y in range(a.y, b.y) {
                for x in range(a.x, b.x) {
                    let p = pos2(x as f32 + 0.5, y as f32 + 0.5);
                    let t = ((p - a).dot(d) / length_sq).clamp(0., 1.);
                    let slot = &mut distance[usize::from(y * side + x)];
                    *slot = slot.min((p.distance(a + d * t) - ring).abs() - radius);
                }
            }
        }
        let mut rgba = Vec::with_capacity(distance.len() * 4);
        for dist in distance {
            let ink = (0.5 - dist).clamp(0., 1.);
            let outer = (0.5 + OUTLINE * scale - dist).clamp(0., 1.);
            let alpha = ink + (outer - ink) * OUTLINE_ALPHA;
            let mix = ink / alpha.max(f32::EPSILON);
            rgba.extend(rgb.map(|c| (edge + (f32::from(c) - edge) * mix).round() as u8));
            rgba.push((alpha * f32::from(opacity) / 100. * 255.).round() as u8);
        }
        CustomCursorImage {
            rgba: rgba.into(),
            size: [side; 2],
            hotspot: <[f32; 2]>::from(transform(hotspot))
                .map(|v| ((v * f32::from(side) / SIDE).round() as u16).min(side - 1)),
        }
    }
}
