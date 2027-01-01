//! Geometry shared by hit testing, the editor, print preview and the printable SVG.
use super::{Bar, Clef, Fragment, spelling, step};

pub trait Ink {
    fn line(&mut self, from: [f32; 2], to: [f32; 2], width: f32);
    fn oval(&mut self, center: [f32; 2], radii: [f32; 2], hollow: bool);
    fn text(&mut self, center: [f32; 2], size: f32, text: &str);
}

pub struct Head<'a> {
    pub fragment: Fragment<'a>,
    pub x: f32,
    pub y: f32,
    natural: bool,
}

pub struct Staff<'a> {
    pub bar: Bar,
    pub clef: Clef,
    pub width: f32,
    pub height: f32,
    pub bottom: f32,
    pub heads: Vec<Head<'a>>,
}

const STEP: f32 = 6.;
const LEFT: f32 = 100.;
const RIGHT: f32 = 32.;

impl<'a> Staff<'a> {
    pub fn new(bar: Bar, clef: Clef, mut fragments: Vec<Fragment<'a>>, width: f32) -> Self {
        fragments.sort_by(|a, b| {
            a.start
                .total_cmp(&b.start)
                .then(a.note.midi.cmp(&b.note.midi))
        });
        let mut low = -4;
        let mut high = 12;
        for f in &fragments {
            let pos = step(f.note.midi) - clef.bottom();
            low = low.min(pos);
            high = high.max(pos);
        }
        let bottom = STEP * f32::from(high) + 32.;
        let height = bottom - STEP * f32::from(low) + 34.;
        let mut staff = Self {
            bar,
            clef,
            width: width.max(LEFT + RIGHT + 80.),
            height,
            bottom,
            heads: Vec::with_capacity(fragments.len()),
        };
        let mut sharp = [false; 80];
        let mut last: Option<(f32, f32)> = None;
        let mut column = 0;
        for fragment in fragments {
            let midi = fragment.note.midi;
            let pos = step(midi);
            let prev = &mut sharp[pos as usize];
            let altered = spelling(midi).1;
            let natural = *prev && !altered;
            *prev = altered;
            let x = staff.x(fragment.start);
            let y = staff.y(midi);
            if let Some((px, py)) = last
                && x - px < 15.
                && (py - y).abs() < 11.
            {
                column = (column + 1) % 3;
            } else {
                column = 0;
            }
            last = Some((x, y));
            staff.heads.push(Head {
                fragment,
                x: x + column as f32 * 14.,
                y,
                natural,
            });
        }
        staff
    }

    pub fn x(&self, beat: f64) -> f32 {
        LEFT + ((beat - self.bar.start) / (self.bar.end - self.bar.start)) as f32
            * (self.width - LEFT - RIGHT)
    }
    pub fn beat(&self, x: f32) -> f64 {
        self.bar.start
            + f64::from((x - LEFT) / (self.width - LEFT - RIGHT)) * (self.bar.end - self.bar.start)
    }
    pub fn y(&self, midi: u8) -> f32 {
        self.bottom - STEP * f32::from(step(midi) - self.clef.bottom())
    }
    pub fn midi(&self, y: f32) -> Option<u8> {
        self.clef.natural(((self.bottom - y) / STEP).round() as i16)
    }
    pub fn hit(&self, x: f32, y: f32) -> Option<&Head<'a>> {
        let distance = |h: &Head<'_>| (x - h.x).hypot(y - h.y);
        self.heads
            .iter()
            .filter(|h| distance(h) <= 10.)
            .min_by(|a, b| distance(a).total_cmp(&distance(b)))
    }

    pub fn lines(&self, ink: &mut impl Ink) {
        let b = self.bottom;
        for i in 0..5 {
            let y = b - 2. * STEP * i as f32;
            ink.line([5., y], [self.width - 6., y], 1.);
        }
        for x in [5., LEFT - 21., self.width - 6.] {
            ink.line([x, b - 8. * STEP], [x, b], 1.4);
        }
        ink.text([18., 13.], 13., &self.bar.number.to_string());
        ink.text([60., b - 36.], 20., &self.bar.meter.0.to_string());
        ink.text([60., b - 12.], 20., &self.bar.meter.1.to_string());
        // Vector clefs keep notation independent of installed music fonts.
        let path: &[(f32, f32)] = match self.clef {
            Clef::Treble => &[
                (24., -5.),
                (20., -10.),
                (21., -16.),
                (26., -21.),
                (32., -21.),
                (37., -17.),
                (38., -11.),
                (35., -5.),
                (29., -2.),
                (22., -2.),
                (16., -6.),
                (13., -12.),
                (13., -19.),
                (16., -27.),
                (31., -44.),
                (33., -52.),
                (30., -60.),
                (26., -63.),
                (23., -59.),
                (21., -53.),
                (22., -43.),
                (32., 9.),
                (31., 15.),
                (28., 18.),
                (22., 18.),
                (19., 15.),
                (20., 12.),
            ],
            Clef::Bass => &[
                (17., -35.),
                (15., -38.),
                (16., -43.),
                (20., -46.),
                (26., -46.),
                (31., -43.),
                (33., -38.),
                (33., -32.),
                (30., -24.),
                (25., -18.),
                (14., -11.),
            ],
        };
        for s in path.windows(2) {
            ink.line([s[0].0, b + s[0].1], [s[1].0, b + s[1].1], 2.5);
        }
        match self.clef {
            Clef::Treble => ink.oval([21., b + 12.], [3., 3.], false),
            Clef::Bass => {
                ink.oval([19., b - 35.], [4., 4.], false);
                for dy in [30., 42.] {
                    ink.oval([40., b - dy], [2., 2.], false);
                }
            }
        }
        if self.heads.is_empty() {
            let x = self.width / 2.;
            ink.line([x - 8., b - 33.], [x + 8., b - 33.], 6.);
        }
    }

    pub fn draw_head(&self, ink: &mut impl Ink, h: &Head<'_>, midi: u8) {
        let x = h.x;
        let y = self.y(midi);
        let f = h.fragment;
        let mut ledger = self.bottom + 12.;
        while ledger <= y {
            ink.line([x - 10., ledger], [x + 10., ledger], 1.3);
            ledger += 12.;
        }
        ledger = self.bottom - 60.;
        while ledger >= y {
            ink.line([x - 10., ledger], [x + 10., ledger], 1.3);
            ledger -= 12.;
        }
        if spelling(midi).1 {
            for dx in [-20., -15.] {
                ink.line([x + dx, y - 9.], [x + dx, y + 9.], 1.3);
            }
            for dy in [-2., 4.] {
                ink.line([x - 23., y + dy], [x - 12., y + dy - 3.], 2.);
            }
        } else if h.natural {
            ink.line([x - 20., y - 10.], [x - 20., y + 5.], 1.5);
            ink.line([x - 15., y - 5.], [x - 15., y + 10.], 1.5);
            for dy in [-3., 5.] {
                ink.line([x - 20., y + dy], [x - 15., y + dy - 2.], 2.);
            }
        }
        let q = (f.end - f.start) * 4. / f64::from(self.bar.meter.1);
        let base = 2_f64.powf(q.log2().floor());
        let dotted = (q - 1.5 * base).abs() < 1e-8;
        let up = if y >= self.bottom - 24. { 1. } else { -1. };
        ink.oval([x, y], [7., 5.], q >= 2. - 1e-8);
        if q < 4. - 1e-8 {
            let u = x + 6. * up;
            let tip = y - 32. * up;
            ink.line([u, y], [u, tip], 1.8);
            let flags = (-base.log2()).clamp(0., 5.) as usize;
            for i in 0..flags {
                let a = tip + up * i as f32 * 5.;
                ink.line([u, a], [u + 8., a + up * 8.], 2.4);
                ink.line([u + 8., a + up * 8.], [u + 8., a + up * 12.], 1.5);
            }
        }
        if dotted {
            ink.oval([x + 12., y - 3.], [2., 2.], false);
        }
        if !dotted && (q - base).abs() > 1e-8 || q > 6. || q < 1. / 32. {
            ink.text([x, y + up * 19.], 10., &format!("{q:.3}q"));
        }
        for side in [-1., 1.] {
            if side < 0. && f.incoming || side > 0. && f.outgoing {
                ink.line(
                    [x + side * 5., y + up * 8.],
                    [x + side * 15., y + up * 12.],
                    1.5,
                );
                ink.line(
                    [x + side * 15., y + up * 12.],
                    [x + side * 24., y + up * 8.],
                    1.5,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Note;

    #[test]
    fn score_layout_hit_test_uses_diatonic_positions_and_separates_unisons() {
        let bar = Bar {
            number: 7,
            meter: (7, 8),
            start: 20.,
            end: 27.,
        };
        let notes = [72, 48, 48].map(|midi| Note {
            midi,
            ..Default::default()
        });
        let fragments = notes
            .iter()
            .enumerate()
            .map(|(i, note)| Fragment {
                note,
                start: if i == 0 { 20. } else { 20.125 },
                end: 21.,
                incoming: false,
                outgoing: false,
            })
            .collect();
        let staff = Staff::new(bar, Clef::Treble, fragments, 720.);
        assert_eq!(staff.heads[1].x, staff.x(20.125));
        assert!(staff.heads[2].x > staff.heads[1].x);
        assert!((staff.beat(staff.x(23.5)) - 23.5).abs() < 1e-6);
        for h in &staff.heads {
            assert_eq!(staff.midi(h.y), Some(h.fragment.note.midi));
            let hit = staff.hit(h.x, h.y).unwrap();
            assert!(std::ptr::eq(hit.fragment.note, h.fragment.note));
        }
    }
}
