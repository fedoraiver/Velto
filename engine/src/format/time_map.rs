use super::{HashSet, Parsed, Project, Reader};
use crate::model::time_map::{Curve, Grouping};

impl Reader<'_> {
    pub(super) fn meter(&mut self) -> Parsed<((u32, u32), Grouping)> {
        let (n, d) = self
            .word("time signature")?
            .split_once('/')
            .ok_or("Use a time signature such as 4/4.")?;
        let n = n
            .parse::<u32>()
            .ok()
            .filter(|n| (1..=32).contains(n))
            .ok_or("The time signature numerator must be between 1 and 32.")?;
        let d = d
            .parse::<u32>()
            .ok()
            .filter(|d| [1, 2, 4, 8, 16].contains(d))
            .ok_or("The time signature denominator must be 1, 2, 4, 8 or 16.")?;
        let mut grouping = Grouping::default();
        while self.more() {
            let lengths = match self.word("meter option")? {
                "groups" if grouping.groups.is_empty() => &mut grouping.groups,
                "accents" if grouping.accents.is_empty() => &mut grouping.accents,
                _ => return Err("Use groups and accents at most once per meter.".into()),
            };
            *lengths = Grouping::parse_lengths(self.word("group lengths")?)?;
        }
        grouping.validate(n)?;
        Ok(((n, d), grouping))
    }
}

struct Tempo {
    line: usize,
    id: String,
    at: (u32, f64),
    tempo: f64,
    curve: Curve,
}

#[derive(Default)]
pub(super) struct Points {
    ids: HashSet<String>,
    meters: Vec<(u32, usize, String, ((u32, u32), Grouping))>,
    tempos: Vec<Tempo>,
}

impl Points {
    pub(super) fn read(&mut self, r: &mut Reader, kind: &str, bars: u32) -> Parsed<()> {
        let id = r.id()?;
        if !self.ids.insert(id.clone()) {
            return Err(format!("Duplicate time map ID '{id}'."));
        }
        if self.ids.len() > 16384 {
            return Err("Use at most 16,384 time map points.".into());
        }
        if kind == "meter_point" {
            let bar = r.number("Meter change bar", 1, bars)?;
            self.meters.push((bar, r.at, id, r.meter()?));
        } else {
            let at = r.bar_beat(bars + 1)?;
            let tempo = r.number("Tempo (BPM)", 20., 400.)?;
            let curve = if r.more() {
                match r.word("incoming tempo curve")? {
                    "linear" => Curve::Linear,
                    "step" => Curve::Step,
                    _ => return Err("Use step or linear for a tempo curve.".into()),
                }
            } else {
                Curve::Step
            };
            self.tempos.push(Tempo {
                line: r.at,
                id,
                at,
                tempo,
                curve,
            });
        }
        Ok(())
    }

    // Resolve bar-relative positions only after the entire meter map is known.
    pub(super) fn resolve(mut self, r: &mut Reader, p: &mut Project) -> Parsed<()> {
        self.meters.sort_by_key(|m| m.0);
        for (bar, line, id, (meter, grouping)) in self.meters {
            r.at = line;
            p.push_grouped_meter(id, bar, meter, grouping)?;
        }
        self.tempos
            .sort_by(|a, b| a.at.0.cmp(&b.at.0).then_with(|| a.at.1.total_cmp(&b.at.1)));
        for point in self.tempos {
            r.at = point.line;
            let beat = p.position_beat(point.at.0, point.at.1)?;
            p.push_tempo(point.id, beat, point.tempo, point.curve)?;
        }
        Ok(())
    }
}
