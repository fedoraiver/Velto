//! Links read the driver's unmodified source. They never write through to either input.
use super::*;
use std::{borrow::Cow, collections::HashMap};

/// Native MIDI domains for occurrence-bound expression. A channel address
/// alone is never a note binding. Always pair it with the occurrence ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteAxis {
    Bend,
    Pressure,
    Slide,
}

impl NoteAxis {
    pub const ALL: [Self; 3] = [Self::Bend, Self::Pressure, Self::Slide];

    pub fn address(self, project: &Project, track: &crate::Track) -> String {
        let channel = project
            .instrument_parts
            .iter()
            .find(|part| part.track == track.id)
            .map(|part| part.midi_channel)
            .or(track.midi_channel)
            .unwrap_or(1);
        let control = match self {
            Self::Bend => "pitch_bend",
            Self::Pressure => "channel_pressure",
            Self::Slide => "cc:74",
        };
        format!("midi:{}:{channel}:{control}", track.id)
    }

    pub fn neutral(self) -> i16 {
        match self {
            Self::Bend | Self::Pressure => 0,
            Self::Slide => 64,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AxisLink {
    /// ID of the instance supplying this axis.
    pub driver: String,
    pub axis: SharedAxis,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SharedAxis {
    Time,
    Value,
}

impl Curves {
    /// Resolve note placement after expanding clips, and after an ordered edit.
    pub fn follow_notes(&mut self, tracks: &[crate::Track]) -> Result<(), String> {
        if self.instances.iter().all(|i| i.note_id.is_none()) {
            return Ok(());
        }
        let mut index = HashMap::new();
        for t in tracks {
            for c in t.all_clips() {
                for n in &c.notes {
                    index.insert(
                        (t.id.as_str(), n.id.as_str()),
                        (c.start + n.start, n.length),
                    );
                }
            }
        }
        for i in &mut self.instances {
            if let Some(note) = i.note_id.as_deref() {
                let target = Target::parse(&i.target).ok_or("Invalid note expression target.")?;
                if !target.supports_note_binding() {
                    return Err(
                        "Use a note expression target such as velocity, pitch bend or pressure."
                            .into(),
                    );
                }
                (i.start,i.length)=*index.get(&(target.track(),note)).ok_or_else(||format!("Unknown note occurrence '{note}' for curve '{}'. Unbind it before deleting the note.",i.id))?;
            }
        }
        Ok(())
    }

    pub(super) fn input<'a>(&'a self, i: &CurveInstance) -> Result<Cow<'a, CurveSource>, String> {
        let raw = self.source(&i.source).ok_or("Unknown curve source.")?;
        let Some(link) = &i.link else {
            return Ok(Cow::Borrowed(raw));
        };
        let driver = self
            .instances
            .iter()
            .find(|d| d.id == link.driver)
            .ok_or("Unknown driver instance.")?;
        if i.id == driver.id || driver.link.is_some() {
            return Err("Choose a separate driver without an axis link.".into());
        }
        let other = self
            .source(&driver.source)
            .ok_or("Unknown driver source.")?;
        raw.validate()?;
        other.validate()?;
        if other.points.len() != raw.points.len() {
            return Err("Linked axes need the same number of knots. Edit both sources together or unlink first.".into());
        }
        let mut result = raw.clone();
        for (n, (p, d)) in result.points.iter_mut().zip(&other.points).enumerate() {
            match link.axis {
                SharedAxis::Time => {
                    let x = |v: f64| v / other.length * raw.length;
                    let before = p.beat;
                    p.beat = x(d.beat);
                    if let Some(handles) = &mut p.handles {
                        let end = x(other.points[n + 1].beat);
                        for [beat, _] in handles {
                            let t = (*beat - before) / (raw.points[n + 1].beat - before);
                            *beat = (p.beat + t * (end - p.beat)).clamp(p.beat, end);
                        }
                    }
                }
                SharedAxis::Value => {
                    if let Some([a, b]) = &mut p.handles {
                        a[1] = (a[1] + (d.value - p.value)).clamp(0., 1.);
                        let end = &other.points[n + 1];
                        let previous = &raw.points[n + 1];
                        b[1] = (b[1]
                            + (end.incoming.unwrap_or(end.value)
                                - previous.incoming.unwrap_or(previous.value)))
                        .clamp(0., 1.);
                    }
                    p.value = d.value;
                    p.incoming = d.incoming;
                    p.step_value = d.step_value;
                    p.midi.clone_from(&d.midi);
                }
            }
        }
        result.validate()?;
        Ok(Cow::Owned(result))
    }

    /// Resolve the optional shared axis, then the local chain. Reuse the result
    /// with CurveInstance::at_effective when preparing a series of reads.
    pub fn effective_source<'a>(
        &'a self,
        i: &CurveInstance,
    ) -> Result<Cow<'a, CurveSource>, String> {
        i.compile(self.input(i)?)
    }

    /// A note-specific curve overrides a global lane only for this occurrence.
    pub fn active_for_note(
        &self,
        address: &str,
        beat: f64,
        note_id: Option<&str>,
    ) -> Option<(&CurveInstance, &CurveSource)> {
        let instance = self
            .instances
            .iter()
            .filter(|i| {
                i.target == address
                    && (i.note_id.is_none() || i.note_id.as_deref() == note_id)
                    && i.contains(beat)
            })
            .max_by(|a, b| {
                a.note_id
                    .is_some()
                    .cmp(&b.note_id.is_some())
                    .then(a.start.total_cmp(&b.start))
            })?;
        Some((instance, self.source(&instance.source)?))
    }

    pub fn at_for_note(&self, address: &str, beat: f64, note_id: Option<&str>) -> Option<f64> {
        let (i, _) = self.active_for_note(address, beat, note_id)?;
        i.at_effective(self.effective_source(i).ok()?.as_ref(), beat)
    }
}

// Prepared lanes are short-lived control-thread data. Unchanged shapes borrow
// the source. Shared axes and enabled transformations compile once per instance.
type Placement<'a> = (&'a CurveInstance, Cow<'a, CurveSource>);

#[derive(Default)]
pub struct PreparedLane<'a> {
    global: Vec<Placement<'a>>,
    notes: HashMap<&'a str, Placement<'a>>,
}

impl Curves {
    /// Index a validated project for repeated lookups when preparing a plan or file.
    pub fn prepare_lanes(
        &self,
    ) -> Result<std::collections::BTreeMap<&str, PreparedLane<'_>>, String> {
        let mut lanes = std::collections::BTreeMap::<_, PreparedLane>::new();
        for instance in &self.instances {
            let lane = lanes.entry(instance.target.as_str()).or_default();
            let placement = (instance, self.effective_source(instance)?);
            if let Some(id) = instance.note_id.as_deref() {
                if lane.notes.insert(id, placement).is_some() {
                    return Err(format!("Duplicate expression for note '{id}'."));
                }
            } else {
                lane.global.push(placement);
            }
        }
        for lane in lanes.values_mut() {
            lane.global.sort_by(|a, b| a.0.start.total_cmp(&b.0.start));
        }
        Ok(lanes)
    }
}

impl<'a> PreparedLane<'a> {
    pub fn global(&self) -> impl Iterator<Item = (&CurveInstance, &CurveSource)> {
        self.global.iter().map(|(i, s)| (*i, s.as_ref()))
    }

    /// The occurrence ID and effective placement for each note override, in no particular order.
    pub fn bindings(&self) -> impl Iterator<Item = (&'a str, &CurveInstance, &CurveSource)> {
        self.notes.iter().map(|(&id, (i, s))| (id, *i, s.as_ref()))
    }

    pub fn at(&self, beat: f64) -> Option<f64> {
        let end = self
            .global
            .partition_point(|(i, _)| i.start <= beat || BeatRange::same_beat(i.start, beat));
        let (i, s) = self.global[..end].last()?;
        i.at_effective(s, beat)
    }

    pub fn at_for_note(&self, beat: f64, id: &str) -> Option<f64> {
        self.notes
            .get(id)
            .and_then(|(i, s)| i.at_effective(s, beat))
            .or_else(|| self.at(beat))
    }
}
