//! Reusable shapes in source beats. Instances map them to project beats and native units.
//! These operations are for editors and control-thread preparation.
use crate::{BeatRange, Project, identifier, media::ClipParameter, parameters::Parameter};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
mod brush;
pub use brush::BrushMode;
mod chain;
mod links;
pub use chain::*;
pub use links::*;
mod shape;
#[cfg(test)]
mod tests;

pub const MAX_POINTS: usize = 20_000;
pub const MAX_INSTANCES: usize = 4096;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Curves {
    pub sources: Vec<CurveSource>,
    pub instances: Vec<CurveInstance>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub presets: Vec<CurvePreset>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CurveSource {
    pub id: String,
    pub length: f64,
    pub points: Vec<CurvePoint>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Interpolation {
    #[default]
    Linear,
    Hold,
    Bezier,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CurvePoint {
    pub id: String,
    /// Local beat from zero through the source length.
    pub beat: f64,
    /// Normalized shape value in [0, 1].
    pub value: f64,
    #[serde(default)]
    pub curve: Interpolation,
    /// Both absolute [beat, value] controls of the outgoing Bézier segment.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handles: Option<[[f64; 2]; 2]>,
    /// Left limit at a discontinuity. A hold segment always keeps its own value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub incoming: Option<f64>,
    /// Preserve a switch's held state when a continuous segment is split.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step_value: Option<f64>,
    /// Equal-time MIDI messages have one right-hand value but retain their wire order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub midi: Option<MidiSequence>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MidiSequence {
    pub order: u32,
    /// Earlier (order, normalized value) pairs at the same beat.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub before: Vec<(u32, f64)>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CurveInstance {
    pub id: String,
    pub source: String,
    /// Start and duration in project beats.
    pub start: f64,
    pub length: f64,
    /// Stable parameter address, independent of display order.
    pub target: String,
    pub transform: CurveTransform,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<AxisLink>,
    /// Stable occurrence ID. The expanded occurrence supplies start and length.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chain: Vec<CurveStage>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CurveTransform {
    pub id: String,
    /// Native values at shape values zero and one. Descending ranges invert the shape.
    pub from: f64,
    pub to: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum CurveChange {
    AddSource {
        source: CurveSource,
    },
    AddInstance {
        instance: CurveInstance,
    },
    /// Replace a local half-open interval, including the final beat at source end.
    ReplaceRange {
        source: String,
        start: f64,
        end: f64,
        points: Vec<CurvePoint>,
    },
    /// Combine sorted local stroke points with the input source used by this instance.
    Brush {
        id: String,
        mode: BrushMode,
        /// Mix or smoothing amount in [0,1].
        amount: f64,
        points: Vec<CurvePoint>,
    },
    UpdateInstance {
        id: String,
        start: Option<f64>,
        length: Option<f64>,
        target: Option<String>,
        from: Option<f64>,
        to: Option<f64>,
    },
    /// Copy the shape under a new source ID. Preserve the instance and transform IDs.
    Detach {
        id: String,
        source: String,
    },
    /// Borrow one normalized axis from another instance's input. Null unlinks.
    SetLink {
        id: String,
        link: Option<AxisLink>,
    },
    /// Follow one expanded note occurrence. Null returns to absolute placement.
    BindNote {
        id: String,
        note_id: Option<String>,
    },
    /// Replace the ordered instance stages. Preserve stage IDs on reorder or bypass.
    SetChain {
        id: String,
        chain: Vec<CurveStage>,
    },
    /// Copy the instance and its stages to a new start beat, keeping its source.
    LinkedCopy {
        id: String,
        instance: String,
        transform: String,
        start: f64,
    },
    /// Write the effective shape to a new source and clear only this instance's stages.
    Bake {
        id: String,
        source: String,
    },
    /// Snapshot a chain under a new project preset ID.
    SavePreset {
        id: String,
        preset: String,
    },
    ApplyPreset {
        id: String,
        preset: String,
    },
    DeletePreset {
        preset: String,
    },
    DeleteInstance {
        id: String,
    },
    DeleteSource {
        id: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Domain {
    pub unit: &'static str,
    pub min: f64,
    pub max: f64,
    /// Zero for a continuous target.
    pub step: f64,
    pub stepped: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target<'a> {
    Clip {
        track: &'a str,
        parameter: ClipParameter,
    },
    Parameter {
        track: &'a str,
        parameter: Parameter,
    },
    Cc {
        track: &'a str,
        channel: u8,
        controller: u8,
    },
    PitchBend {
        track: &'a str,
        channel: u8,
    },
    ChannelPressure {
        track: &'a str,
        channel: u8,
    },
    Velocity {
        track: &'a str,
    },
    /// The project resolves the current track from the stable instance ID.
    Plugin {
        format: crate::plugins::PluginFormat,
        track: &'a str,
        instance: &'a str,
        param_id: u32,
    },
    /// Project data only. Never resolves or loads a plugin.
    Mock {
        track: &'a str,
        parameter: &'a str,
    },
}

impl<'a> Target<'a> {
    pub fn parse(address: &'a str) -> Option<Self> {
        if let Some((uid, parameter)) = ClipParameter::parse(address) {
            parameter.domain()?;
            return Some(Self::Clip {
                track: uid.split_once(':')?.0,
                parameter,
            });
        }
        fn number(s: &str, min: u8, max: u8) -> Option<u8> {
            let n = s.parse::<u8>().ok()?;
            ((min..=max).contains(&n) && !s.starts_with('+') && (s == "0" || !s.starts_with('0')))
                .then_some(n)
        }
        let mut fields = address.split(':');
        let kind = fields.next()?;
        let track = fields.next().filter(|id| identifier(id))?;
        let key = fields.next()?;
        let target = match (kind, key) {
            ("plugin", _) => {
                let (prefix, id) = key.split_once('_')?;
                let format = crate::plugins::PluginFormat::from_key(prefix)?;
                let param_id = id.parse::<u32>().ok()?;
                if param_id == u32::MAX
                    || (format == crate::plugins::PluginFormat::Vst2 && param_id >= i32::MAX as u32)
                    || id.starts_with('+')
                    || id.len() > 1 && id.starts_with('0')
                {
                    return None;
                }
                Self::Plugin {
                    format,
                    track: "",
                    instance: track,
                    param_id,
                }
            }
            ("track", "velocity") => Self::Velocity { track },
            ("track", _) => Self::Parameter {
                track,
                parameter: Parameter::from_key(key).filter(|p| p.range().is_some())?,
            },
            ("mock", _) if identifier(key) => Self::Mock {
                track,
                parameter: key,
            },
            ("midi", _) => {
                let channel = number(key, 1, 16)?;
                match fields.next()? {
                    "cc" => Self::Cc {
                        track,
                        channel,
                        controller: number(fields.next()?, 0, 127)?,
                    },
                    "pitch_bend" => Self::PitchBend { track, channel },
                    "channel_pressure" => Self::ChannelPressure { track, channel },
                    _ => return None,
                }
            }
            _ => return None,
        };
        fields.next().is_none().then_some(target)
    }

    pub fn track(self) -> &'a str {
        match self {
            Self::Clip { track, .. }
            | Self::Plugin { track, .. }
            | Self::Parameter { track, .. }
            | Self::Cc { track, .. }
            | Self::PitchBend { track, .. }
            | Self::ChannelPressure { track, .. }
            | Self::Velocity { track }
            | Self::Mock { track, .. } => track,
        }
    }

    /// Whether the target can override a global curve for one note occurrence.
    pub fn supports_note_binding(self) -> bool {
        matches!(
            self,
            Self::Velocity { .. }
                | Self::Cc { .. }
                | Self::PitchBend { .. }
                | Self::ChannelPressure { .. }
                | Self::Mock { .. }
        )
    }

    pub fn domain(self) -> Domain {
        let (unit, min, max, step) = match self {
            Self::Clip { parameter, .. } => {
                return parameter.domain().expect("automatable clip parameter");
            }
            Self::Parameter { parameter, .. } => {
                let range = parameter.range().expect("numeric parameter");
                (parameter.unit(), *range.start(), *range.end(), 0.)
            }
            Self::Cc { .. } | Self::ChannelPressure { .. } => ("midi7", 0., 127., 1.),
            Self::PitchBend { .. } => ("bend", -8192., 8191., 1.),
            Self::Velocity { .. } => ("velocity", 1., 127., 1.),
            Self::Mock { .. } => ("%", 0., 100., 0.),
            Self::Plugin { .. } => ("normalized", 0., 1., 0.),
        };
        Domain {
            unit,
            min,
            max,
            step,
            stepped: matches!(self, Self::Cc { controller: 64, .. }),
        }
    }
}

impl Domain {
    pub fn contains(self, value: f64) -> bool {
        (self.min..=self.max).contains(&value) && (self.step == 0. || value.fract() == 0.)
    }
}

impl CurveTransform {
    pub fn native(&self, value: f64, domain: Domain) -> f64 {
        let mapped = (self.from + value * (self.to - self.from)).clamp(domain.min, domain.max);
        if domain.step == 0. {
            mapped
        } else {
            mapped.round()
        }
    }

    pub fn normalized(&self, native: f64) -> Option<f64> {
        let value = (native - self.from) / (self.to - self.from);
        (0.0..=1.0).contains(&value).then_some(value)
    }
}

impl CurveInstance {
    pub fn contains(&self, beat: f64) -> bool {
        beat.is_finite()
            && (beat >= self.start || BeatRange::same_beat(beat, self.start))
            && (beat <= self.start + self.length
                || BeatRange::same_beat(beat, self.start + self.length))
    }

    pub fn local_beat(&self, source: &CurveSource, beat: f64) -> f64 {
        if BeatRange::same_beat(beat, self.start) {
            return 0.;
        }
        if BeatRange::same_beat(beat, self.start + self.length) {
            return source.length;
        }
        (beat - self.start) / self.length * source.length
    }

    pub fn project_beat(&self, source: &CurveSource, local: f64) -> f64 {
        self.start + local / source.length * self.length
    }

    /// Samples outside the instance return None. Both endpoints are readable.
    pub fn at(&self, source: &CurveSource, beat: f64) -> Option<f64> {
        self.at_effective(self.effective_source(source).ok()?.as_ref(), beat)
    }

    /// Sample an already compiled source, including any shared axis.
    pub fn at_effective(&self, source: &CurveSource, beat: f64) -> Option<f64> {
        if self.source != source.id || !self.contains(beat) {
            return None;
        }
        let domain = Target::parse(&self.target)?.domain();
        let local = self.local_beat(source, beat).clamp(0., source.length);
        Some(
            self.transform
                .native(source.at(local, domain.stepped)?, domain),
        )
    }

    /// Input to lane editors, in project beats and native units. Keep IDs for write-back.
    pub fn native_points<'a>(
        &'a self,
        source: &'a CurveSource,
    ) -> impl Iterator<Item = (&'a str, f64, f64)> + 'a {
        let domain = Target::parse(&self.target).map(Target::domain);
        source.points.iter().filter_map(move |p| {
            let domain = domain.filter(|_| self.source == source.id)?;
            Some((
                p.id.as_str(),
                self.project_beat(source, p.beat),
                self.transform.native(p.y(domain.stepped), domain),
            ))
        })
    }
}

impl Curves {
    /// Pure preview. Changes are ordered, references and target conflicts are
    /// checked against the complete result, and the original is never mutated.
    pub fn edited(&self, project: &Project, changes: Vec<CurveChange>) -> Result<Self, String> {
        use CurveChange::*;
        if !(1..=128).contains(&changes.len()) {
            return Err("Use 1 to 128 curve changes. Send each stroke as one point array.".into());
        }
        let mut next = self.clone();
        for change in changes {
            match change {
                AddSource { source } => {
                    source.validate()?;
                    if next.source(&source.id).is_some() {
                        return Err("Duplicate curve source ID.".into());
                    }
                    next.sources.push(source);
                }
                AddInstance { instance } => {
                    validate_chain(&instance.chain)?;
                    if next.instances.iter().any(|i| i.id == instance.id) {
                        return Err("Duplicate curve instance ID.".into());
                    }
                    next.instances.push(instance);
                }
                ReplaceRange {
                    source,
                    start,
                    end,
                    points,
                } => {
                    let shape = next
                        .sources
                        .iter_mut()
                        .find(|s| s.id == source)
                        .ok_or("Unknown curve source.")?;
                    *shape = shape.replace_range(BeatRange { start, end }, points)?;
                }
                Brush {
                    id,
                    mode,
                    amount,
                    points,
                } => {
                    let i = next
                        .instances
                        .iter()
                        .find(|i| i.id == id)
                        .ok_or("Unknown curve instance.")?;
                    let stepped = project.curve_target(&i.target)?.domain().stepped;
                    let s = next
                        .sources
                        .iter_mut()
                        .find(|s| s.id == i.source)
                        .ok_or("Unknown curve source.")?;
                    *s = s.brush(points, mode, amount, stepped)?;
                }
                UpdateInstance {
                    id,
                    start,
                    length,
                    target,
                    from,
                    to,
                } => {
                    let i = next
                        .instances
                        .iter_mut()
                        .find(|i| i.id == id)
                        .ok_or("Unknown curve instance.")?;
                    if start.is_none()
                        && length.is_none()
                        && target.is_none()
                        && from.is_none()
                        && to.is_none()
                    {
                        return Err("Specify an instance property to update.".into());
                    }
                    if i.note_id.is_some()
                        && (start.is_some_and(|v| v != i.start)
                            || length.is_some_and(|v| v != i.length))
                    {
                        return Err("Unbind the note before changing the instance span.".into());
                    }
                    i.start = start.unwrap_or(i.start);
                    i.length = length.unwrap_or(i.length);
                    if let Some(target) = target {
                        i.target = target;
                    }
                    i.transform.from = from.unwrap_or(i.transform.from);
                    i.transform.to = to.unwrap_or(i.transform.to);
                }
                SetLink { id, link } => next.instance_mut(&id)?.link = link,
                BindNote { id, note_id } => {
                    next.instance_mut(&id)?.note_id = note_id;
                    next.follow_notes(&project.tracks)?;
                }
                SetChain { id, chain } => {
                    validate_chain(&chain)?;
                    next.instance_mut(&id)?.chain = chain;
                }
                LinkedCopy {
                    id,
                    instance,
                    transform,
                    start,
                } => {
                    if next
                        .instances
                        .iter()
                        .any(|i| i.id == instance || i.transform.id == transform)
                    {
                        return Err("Choose new instance and transform IDs.".into());
                    }
                    let mut copy = next.instance_mut(&id)?.clone();
                    copy.id = instance;
                    copy.transform.id = transform;
                    copy.start = start;
                    copy.note_id = None;
                    next.instances.push(copy);
                }
                SavePreset { id, preset } => {
                    if next.presets.iter().any(|p| p.id == preset) {
                        return Err("Choose a new curve preset ID.".into());
                    }
                    let chain = next.instance_mut(&id)?.chain.clone();
                    next.presets.push(CurvePreset { id: preset, chain });
                }
                ApplyPreset { id, preset } => {
                    let chain = next
                        .presets
                        .iter()
                        .find(|p| p.id == preset)
                        .ok_or("Unknown curve preset.")?
                        .chain
                        .clone();
                    next.instance_mut(&id)?.chain = chain;
                }
                DeletePreset { preset } => {
                    let index = next
                        .presets
                        .iter()
                        .position(|p| p.id == preset)
                        .ok_or("Unknown curve preset.")?;
                    next.presets.remove(index);
                }
                Detach { ref id, ref source } | Bake { ref id, ref source } => {
                    if next.source(source).is_some() {
                        return Err("Choose a new source ID.".into());
                    }
                    next.follow_notes(&project.tracks)?;
                    let instance = next
                        .instances
                        .iter()
                        .find(|i| i.id == *id)
                        .ok_or("Unknown curve instance.")?;
                    let bake = matches!(change, Bake { .. });
                    let mut copy = if bake {
                        next.effective_source(instance)?
                    } else {
                        next.input(instance)?
                    }
                    .into_owned();
                    let instance = next.instance_mut(id)?;
                    instance.link = None;
                    if bake {
                        instance.chain.clear();
                    }
                    copy.id = source.clone();
                    instance.source = source.clone();
                    next.sources.push(copy);
                }
                DeleteInstance { id } => {
                    let index = next
                        .instances
                        .iter()
                        .position(|i| i.id == id)
                        .ok_or("Unknown curve instance.")?;
                    next.instances.remove(index);
                }
                DeleteSource { id } => {
                    if next.instances_for(&id).next().is_some() {
                        return Err(format!("Curve source '{id}' still has instances."));
                    }
                    let index = next
                        .sources
                        .iter()
                        .position(|s| s.id == id)
                        .ok_or("Unknown curve source.")?;
                    next.sources.remove(index);
                }
            }
            if next
                .sources
                .iter()
                .map(CurveSource::event_count)
                .sum::<usize>()
                > MAX_POINTS
            {
                return Err("Too many curve points.".into());
            }
        }
        next.follow_notes(&project.tracks)?;
        next.validate(project)?;
        Ok(next)
    }

    fn instance_mut(&mut self, id: &str) -> Result<&mut CurveInstance, String> {
        self.instances
            .iter_mut()
            .find(|i| i.id == id)
            .ok_or_else(|| "Unknown curve instance.".into())
    }

    pub fn source(&self, id: &str) -> Option<&CurveSource> {
        self.sources.iter().find(|s| s.id == id)
    }

    /// References are one-way. A source with no instances remains available for reuse.
    pub fn instances_for<'a>(&'a self, source: &'a str) -> impl Iterator<Item = &'a CurveInstance> {
        self.instances.iter().filter(move |i| i.source == source)
    }

    /// Touching instances share a boundary. The one starting at the boundary wins.
    pub fn active(&self, address: &str, beat: f64) -> Option<(&CurveInstance, &CurveSource)> {
        self.active_for_note(address, beat, None)
    }

    pub fn at(&self, address: &str, beat: f64) -> Option<f64> {
        self.at_for_note(address, beat, None)
    }

    pub fn validate(&self, project: &Project) -> Result<(), String> {
        let legacy: usize = project
            .tracks
            .iter()
            .map(|t| {
                t.automation.len()
                    + t.clips
                        .iter()
                        .filter_map(|c| c.media.as_ref())
                        .map(|m| m.edits.envelope.len())
                        .sum::<usize>()
            })
            .sum();
        if self.instances.len() > MAX_INSTANCES
            || legacy
                + self
                    .sources
                    .iter()
                    .map(CurveSource::event_count)
                    .sum::<usize>()
                > MAX_POINTS
        {
            return Err(
                "Use at most 4,096 instances and 20,000 points including track and clip automation.".into(),
            );
        }
        let mut sources = HashSet::new();
        for source in &self.sources {
            if !sources.insert(&source.id) {
                return Err("Duplicate curve source ID.".into());
            }
            source.validate()?;
        }
        self.validate_presets()?;
        let mut expanded = 0;
        let mut instances = HashSet::new();
        let mut transforms = HashSet::new();
        let mut spans = Vec::new();
        for i in &self.instances {
            if !identifier(&i.id)
                || !identifier(&i.transform.id)
                || !instances.insert(&i.id)
                || !transforms.insert(&i.transform.id)
            {
                return Err("Use unique, valid instance and transform IDs.".into());
            }
            if !sources.contains(&i.source) {
                return Err(format!("Unknown curve source '{}'.", i.source));
            }
            let target = project.curve_target(&i.target)?;
            let domain = target.domain();
            if !domain.contains(i.transform.from)
                || !domain.contains(i.transform.to)
                || i.transform.from == i.transform.to
            {
                return Err(format!(
                    "Choose distinct native range endpoints for '{}'.",
                    i.target
                ));
            }
            let span = BeatRange {
                start: i.start,
                end: i.start + i.length,
            };
            if !span.within(project.beats()) {
                return Err(format!("Curve instance '{}' is outside the project.", i.id));
            }
            if !i.chain.is_empty() || i.link.is_some() {
                let effective = self.effective_source(i)?;
                if matches!(effective, std::borrow::Cow::Owned(_)) {
                    expanded += effective.points.len();
                    if expanded > MAX_EXPANDED_POINTS {
                        return Err("Too many transformed curve points across instances.".into());
                    }
                }
            }
            spans.push(((&i.target, &i.note_id), span));
        }
        spans.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.start.total_cmp(&b.1.start)));
        for pair in spans.windows(2) {
            let [(a, left), (b, right)] = pair else {
                unreachable!()
            };
            if a == b && left.end > right.start && !BeatRange::same_beat(left.end, right.start) {
                return Err(format!("Overlapping curve instances for '{}'.", a.0));
            }
        }
        Ok(())
    }
}

impl Project {
    pub fn curve_target<'a>(&'a self, address: &'a str) -> Result<Target<'a>, String> {
        if let Some(Target::Plugin {
            format,
            instance,
            param_id,
            ..
        }) = Target::parse(address)
        {
            let (track, _, _, device) = self
                .plugin_devices()
                .find(|(_, _, _, device)| device.instance_id == instance)
                .ok_or_else(|| format!("Unknown plugin curve instance '{instance}'."))?;
            if device.format != format {
                return Err("Plugin curve format does not match its device.".into());
            }
            return Ok(Target::Plugin {
                format,
                track: &track.id,
                instance,
                param_id,
            });
        }
        if address.starts_with("clip:") {
            // Inactive placements retain their bindings for thaw. Parameter
            // edits still resolve only against the active placement list.
            return ClipParameter::parse(address)
                .filter(|(_, parameter)| parameter.domain().is_some())
                .and_then(|(uid, parameter)| {
                    self.tracks.iter().find_map(|track| {
                        let clip = track.all_clips().find(|clip| clip.uid == uid)?;
                        clip.media.as_ref()?;
                        Some(Target::Clip {
                            track: &track.id,
                            parameter,
                        })
                    })
                })
                .ok_or_else(|| format!("Unknown clip curve target '{address}'."));
        }
        Target::parse(address)
            .filter(|target| self.tracks.iter().any(|t| t.id == target.track()))
            .ok_or_else(|| format!("Unknown curve target '{address}'."))
    }

    /// Velocity is sampled once at the occurrence onset, leaving the pattern untouched.
    pub fn note_velocity(
        &self,
        track: &crate::Track,
        clip: &crate::Clip,
        note: &crate::Note,
    ) -> u8 {
        self.curves
            .at_for_note(
                &format!("track:{}:velocity", track.id),
                clip.start + note.start,
                Some(&note.id),
            )
            .map_or(note.velocity, |v| v as u8)
    }
}
