//! Resolve stable project IDs once, before allocating the engine's delay lines.
mod modulation;
use crate::{Project, Track};
use modulation::{Controls, Pass};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};

pub const MAX_SENDS: usize = 16;
pub const MAX_INSERTS: usize = 16;
pub const MAX_INSERT_FRAMES: usize = 16_384;
const MAX_PATH_FRAMES: usize = 65_536;
const MAX_BUFFER_FRAMES: usize = 2_097_152;

/// Canonical positive decimal number for a bus address or instrument output.
/// The host checks availability against the instance's native layout.
pub fn parse_bus_number(value: &str) -> Option<u32> {
    if !matches!(value.as_bytes().first(), Some(b'1'..=b'9')) {
        return None;
    }
    value.parse().ok()
}

/// Validate an explicit sidechain suffix before writing it into project text.
pub fn input_bus_index(value: &str) -> Result<usize, String> {
    bus_index(value, "input")
}

fn bus_index(value: &str, direction: &str) -> Result<usize, String> {
    parse_bus_number(value)
        .and_then(|n| usize::try_from(n).ok())
        .ok_or_else(|| {
            format!("Use a positive 32-bit auxiliary {direction} index without leading zeros.")
        })
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Tap {
    Pre,
    Post,
    Output { insert: String, bus: usize },
}

impl Tap {
    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "pre" => Ok(Self::Pre),
            "post" => Ok(Self::Post),
            _ => {
                let (insert, bus) = value
                    .split_once(':')
                    .filter(|(id, _)| crate::identifier(id))
                    .ok_or("Choose pre, post or insert:bus for the send tap.")?;
                Ok(Self::Output {
                    insert: insert.into(),
                    bus: bus_index(bus, "output")?,
                })
            }
        }
    }

    pub fn key(&self) -> String {
        match self {
            Self::Pre => "pre".into(),
            Self::Post => "post".into(),
            Self::Output { insert, bus } => format!("{insert}:{bus}"),
        }
    }
}

impl TryFrom<String> for Tap {
    type Error = String;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(&value)
    }
}

impl From<Tap> for String {
    fn from(value: Tap) -> String {
        value.key()
    }
}

#[cfg(test)]
mod vst2;

#[test]
fn bus_metadata_round_trips_only_canonical_positive_addresses() {
    for index in [1, 17, 35, 64, 128, u32::MAX] {
        let key = format!("drums:{index}");
        let tap = Tap::parse(&key).unwrap();
        assert_eq!(input_bus_index(&index.to_string()).unwrap(), index as usize);
        assert_eq!(tap.key(), key);
        assert_eq!(serde_json::to_value(&tap).unwrap(), key);
        assert_eq!(serde_json::from_value::<Tap>(key.into()).unwrap(), tap);
    }
    for index in ["", "0", "01", "+1", "-1", "15:1", " 1", "1 ", "4294967296"] {
        assert!(input_bus_index(index).is_err());
        let error = Tap::parse(&format!("drums:{index}")).unwrap_err();
        assert!(error.contains("output index"));
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SendRoute {
    pub id: String,
    pub tap: Tap,
    pub target: String,
    pub gain_db: f32,
}

impl SendRoute {
    pub fn targets(&self, inlet: &str) -> bool {
        self.target == inlet
            || self
                .target
                .strip_prefix(inlet)
                .is_some_and(|s| s.starts_with(':'))
    }

    pub fn address(&self, track: &Track) -> String {
        format!("send:{}:{}:gain", track.id, self.id)
    }

    pub fn resolve<'a>(p: &'a Project, address: &str) -> Option<(&'a Track, &'a Self)> {
        let (track, id) = address
            .strip_prefix("send:")?
            .strip_suffix(":gain")?
            .split_once(':')?;
        let track = p.tracks.iter().find(|t| t.id == track)?;
        Some((track, track.sends.iter().find(|s| s.id == id)?))
    }

    pub fn describe(&self, track: &Track) -> serde_json::Value {
        serde_json::json!({"address":self.address(track),"track":track.id,"send":self.id,
            "key":"gain","type":"number","unit":"dB","min":-90,"max":12,
            "value":self.gain_db,"writable":true,"automatable":false})
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Insert {
    pub id: String,
    pub latency_frames: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<crate::plugins::PluginDevice>,
}

/// Indices refer to the immutable project. A missing send denotes the main output.
#[derive(Debug)]
pub struct Edge {
    pub send: Option<usize>,
    pub target: Option<usize>,
    pub sidechain: Option<usize>,
    pub input_bus: usize,
    /// Source insert position and auxiliary output bus, before later inserts.
    pub output_bus: Option<(usize, usize)>,
    /// An instrument part owns its MIDI and strip independently of the
    /// track hosting its processor. Only the processor feeds this edge.
    part_return: bool,
    pub delay_frames: usize,
    pub enabled: bool,
}

impl Edge {
    fn carries_strip(&self) -> bool {
        self.sidechain.is_none() && !self.part_return
    }

    fn connected(&self, source: &Track) -> bool {
        self.output_bus.is_none_or(|(slot, _)| {
            source.inserts[slot]
                .device
                .as_ref()
                .is_some_and(|d| !d.bypassed)
        })
    }
}

#[derive(Debug, Default, Clone)]
pub struct InsertTiming {
    pub arrival: usize,
    pub main_delay: usize,
    /// Connected auxiliary addresses in ascending order, one entry per buffer.
    /// The main path is implicit. Mute and solo do not change the wiring.
    pub input_buses: Vec<u32>,
    pub output_buses: Vec<u32>,
}

#[derive(Debug, Default, Clone)]
pub struct StripTiming {
    pub source_delay: usize,
    pub inserts: Vec<InsertTiming>,
    /// Additional wait between the pre-fader tap and a later detector.
    pub fader_delay: usize,
    pub output_latency: usize,
}

#[derive(Debug)]
pub struct Routing {
    controls: Controls,
    pub outputs: Vec<Option<usize>>,
    pub edges: Vec<Vec<Edge>>,
    pub order: Vec<usize>,
    /// Instruments admitted to the executor, including isolated sidechain inputs.
    pub sources: Vec<bool>,
    /// Strips with an audible path to the master (for display).
    pub channels: Vec<bool>,
    /// Strips needed by active audio and sidechain dependencies.
    pub required: Vec<bool>,
    /// Prefix needed for the last active tap. Auxiliary-only stems can stop
    /// before later devices and must not authorize their sidechain sources.
    pub required_inserts: Vec<usize>,
    pub timing: Vec<StripTiming>,
    pub latency_frames: usize,
}

type Diagnostic = (usize, String);

impl Project {
    pub fn routing(&self) -> Result<Routing, Diagnostic> {
        let tracks = &self.tracks;
        let n = tracks.len();
        let mut ids = HashMap::new();
        for (i, t) in tracks.iter().enumerate() {
            if ids.insert(t.id.as_str(), i).is_some() {
                return Err((t.line, format!("Duplicate track ID '{}'.", t.id)));
            }
        }
        let mut edges = Vec::with_capacity(n);
        let parts: HashMap<_, _> = self
            .instrument_parts
            .iter()
            .map(|part| (part.track.as_str(), part))
            .collect();
        let mut dependencies = vec![0usize; n];
        let mut count = 0;
        for (i, t) in tracks.iter().enumerate() {
            let error = |msg: &str| (t.line, msg.to_owned());
            count += t.sends.len() + t.inserts.len();
            if count > 2048 || t.sends.len() > MAX_SENDS || t.inserts.len() > MAX_INSERTS {
                return Err(error(
                    "Use up to 16 sends and 16 inserts per track, 2048 total per project.",
                ));
            }
            let mut seen = HashSet::new();
            for slot in &t.inserts {
                if slot.latency_frames > MAX_INSERT_FRAMES || !seen.insert(&slot.id) {
                    return Err(error(
                        "Use unique insert IDs and 0 to 16384 latency frames.",
                    ));
                }
            }
            seen.clear();
            let mut outgoing = Vec::with_capacity(1 + t.sends.len());
            let mut connect = |send,
                               target: Option<&str>,
                               slot: Option<&str>,
                               output_bus: Option<(usize, usize)>| {
                let target = target
                    .map(|id| {
                        ids.get(id)
                            .copied()
                            .ok_or_else(|| error(&format!("Unknown output track '{id}'.")))
                    })
                    .transpose()?;
                if target == Some(i) {
                    return Err(error("Routing to the same track creates a cycle."));
                }
                let mut sidechain = None;
                let mut input_bus = 0;
                if let Some(j) = target {
                    dependencies[j] += 1;
                    if let Some(id) = slot {
                        let (id, bus) = id.split_once(':').unwrap_or((id, "1"));
                        let position = tracks[j]
                            .inserts
                            .iter()
                            .position(|s| s.id == id)
                            .ok_or_else(|| {
                                error(&format!(
                                    "Unknown sidechain insert '{}:{id}'.",
                                    tracks[j].id
                                ))
                            })?;
                        let device = tracks[j].inserts[position].device.as_ref();
                        input_bus = input_bus_index(bus).map_err(|msg| error(&msg))?;
                        if input_bus > 1 && device.is_none() {
                            return Err(error("Additional inputs require a placed plugin."));
                        }
                        sidechain = Some(position);
                    }
                }
                let part_return = sidechain.is_none()
                    && target.zip(output_bus).is_some_and(|(j, (k, bus))| {
                        parts.get(tracks[j].id.as_str()).is_some_and(|part| {
                            (bus as u32).checked_add(1) == Some(part.output)
                                && t.inserts[k]
                                    .device
                                    .as_ref()
                                    .is_some_and(|d| d.instance_id == part.instance)
                        })
                    });
                outgoing.push(Edge {
                    send,
                    target,
                    sidechain,
                    input_bus,
                    output_bus,
                    part_return,
                    delay_frames: 0,
                    enabled: false,
                });
                Ok(())
            };
            connect(None, t.output.as_deref(), None, None)?;
            for (k, send) in t.sends.iter().enumerate() {
                if !seen.insert(&send.id) || !(-90.0..=12.0).contains(&send.gain_db) {
                    return Err(error("Use unique send IDs and -90 to +12 dB."));
                }
                let (target, slot) = send
                    .target
                    .split_once(':')
                    .map_or((send.target.as_str(), None), |(id, slot)| (id, Some(slot)));
                let output_bus = if let Tap::Output { insert, bus } = &send.tap {
                    let position = t
                        .inserts
                        .iter()
                        .position(|s| s.id == *insert && s.device.is_some())
                        .ok_or_else(|| {
                            error("Auxiliary outputs require a placed plugin on this track.")
                        })?;
                    if *bus == 0 || u32::try_from(*bus).is_err() {
                        return Err(error("Use a positive 32-bit auxiliary output index."));
                    }
                    Some((position, *bus))
                } else {
                    None
                };
                connect(Some(k), Some(target), slot, output_bus)?;
            }
            edges.push(outgoing);
        }

        // Stable tie breaking also fixes floating-point summation order across track moves.
        let mut ready: BTreeSet<_> = tracks
            .iter()
            .enumerate()
            .filter(|(i, _)| dependencies[*i] == 0)
            .map(|(i, t)| (&t.id, i))
            .collect();
        let mut order = Vec::with_capacity(n);
        while let Some((_, i)) = ready.pop_first() {
            order.push(i);
            for j in edges[i].iter().filter_map(|e| e.target) {
                dependencies[j] -= 1;
                if dependencies[j] == 0 {
                    ready.insert((&tracks[j].id, j));
                }
            }
        }
        if let Some(i) = dependencies.iter().position(|&d| d > 0) {
            return Err((
                tracks[i].line,
                format!("Routing creates a cycle at '{}'.", tracks[i].id),
            ));
        }
        let mut route = Routing {
            controls: Controls::compile(self).map_err(|error| (1, error))?,
            outputs: edges.iter().map(|row| row[0].target).collect(),
            order,
            edges,
            sources: vec![false; n],
            channels: vec![false; n],
            required: vec![false; n],
            required_inserts: vec![0; n],
            timing: tracks
                .iter()
                .map(|t| StripTiming {
                    inserts: vec![InsertTiming::default(); t.inserts.len()],
                    ..Default::default()
                })
                .collect(),
            latency_frames: 0,
        };
        route.align(tracks)?;
        route.audibility(tracks);
        Ok(route)
    }
}

fn passes<'a>(
    order: &'a [usize],
    split: &'a [(usize, Pass)],
) -> impl DoubleEndedIterator<Item = (usize, Pass)> + 'a {
    order
        .iter()
        .take(if split.is_empty() { order.len() } else { 0 })
        .map(|&i| (i, Pass::Whole))
        .chain(split.iter().copied())
}

impl Routing {
    /// Shared by dependency inspection and the audio scheduler.
    pub fn modulation_plan(&self) -> Option<&crate::modulation::Plan> {
        self.controls.plan.as_ref()
    }

    pub fn modulation_delay(&self, link: usize) -> usize {
        self.controls.link_delay[link]
    }

    pub fn detector_delay(&self, node: usize) -> usize {
        self.controls.detector_delay[node]
    }

    pub fn modulator_latency(&self, node: usize) -> usize {
        self.controls.latency[node]
    }

    /// Align local input and all bus feeds, then the main and key at each insert.
    /// Retain the same timing across mute/solo changes.
    fn align(&mut self, tracks: &[Track]) -> Result<(), Diagnostic> {
        let mut frames = 0;
        for index in 0..self.controls.passes.len().max(self.order.len()) {
            let (i, pass) = if self.controls.passes.is_empty() {
                (self.order[index], Pass::Whole)
            } else {
                self.controls.passes[index]
            };
            if pass == Pass::Node || pass == Pass::Post {
                frames += self.controls.align(i, pass, &mut self.timing);
                if pass == Pass::Node {
                    continue;
                }
            } else {
                let strip = &mut self.timing[i];
                let mut latency = strip.source_delay;
                frames += latency;
                for (slot, timing) in tracks[i].inserts.iter().zip(&mut strip.inserts) {
                    timing.arrival = timing.arrival.max(latency);
                    timing.main_delay = timing.arrival - latency;
                    frames += timing.main_delay + slot.latency_frames;
                    latency = timing.arrival + slot.latency_frames;
                    if latency > MAX_PATH_FRAMES {
                        return Err((tracks[i].line, "Routing path exceeds 65536 frames.".into()));
                    }
                }
                strip.output_latency = latency;
            }
            let latency = self.timing[i].output_latency;
            for edge in &self.edges[i] {
                if !pass.carries(&tracks[i], edge) {
                    continue;
                }
                if let Some((slot, bus)) = edge.output_bus {
                    self.timing[i].inserts[slot].output_buses.push(bus as u32);
                }
                if let (Some(j), Some(slot)) = (edge.target, edge.sidechain) {
                    self.timing[j].inserts[slot]
                        .input_buses
                        .push(edge.input_bus as u32);
                }
                let latency = edge.output_bus.map_or(latency, |(k, _)| {
                    self.timing[i].inserts[k].arrival + tracks[i].inserts[k].latency_frames
                });
                let arrival = match (edge.target, edge.sidechain) {
                    (None, _) => &mut self.latency_frames,
                    (Some(j), None) => &mut self.timing[j].source_delay,
                    (Some(j), Some(k)) => &mut self.timing[j].inserts[k].arrival,
                };
                *arrival = (*arrival).max(latency);
            }
        }
        for (i, row) in self.edges.iter_mut().enumerate() {
            for insert in &mut self.timing[i].inserts {
                for buses in [&mut insert.input_buses, &mut insert.output_buses] {
                    buses.sort_unstable();
                    buses.dedup();
                }
            }
            for edge in row {
                let arrival = match (edge.target, edge.sidechain) {
                    (None, _) => self.latency_frames,
                    (Some(j), None) => self.timing[j].source_delay,
                    (Some(j), Some(k)) => self.timing[j].inserts[k].arrival,
                };
                let departure = edge.output_bus.map_or_else(
                    || {
                        let strip = &self.timing[i];
                        strip.output_latency
                            - if edge.post(&tracks[i]) {
                                0
                            } else {
                                strip.fader_delay
                            }
                    },
                    |(k, _)| {
                        self.timing[i].inserts[k].arrival + tracks[i].inserts[k].latency_frames
                    },
                );
                edge.delay_frames = arrival - departure;
                frames += edge.delay_frames;
            }
            if frames > MAX_BUFFER_FRAMES {
                return Err((
                    tracks[i].line,
                    "Routing exceeds the 2097152 frame delay budget.".into(),
                ));
            }
        }
        Ok(())
    }

    fn audibility(&mut self, tracks: &[Track]) {
        let solo = tracks.iter().any(|t| t.solo);
        let mut audible = vec![false; tracks.len()];
        for &i in self.order.iter().rev() {
            let main = self.edges[i]
                .iter()
                .filter(|e| e.carries_strip() && e.connected(&tracks[i]));
            audible[i] =
                !tracks[i].mute && main.clone().any(|e| e.target.is_none_or(|j| audible[j]));
            self.sources[i] = audible[i]
                && (!solo
                    || tracks[i].solo
                    || main.filter_map(|e| e.target).any(|j| self.sources[j]));
        }
        // Soloing a bus must not open a parallel dry output of one of its inputs.
        let mut downstream = vec![false; tracks.len()];
        for &i in &self.order {
            downstream[i] |= tracks[i].solo && audible[i];
            self.channels[i] = self.sources[i] || downstream[i];
            for e in &mut self.edges[i] {
                if !e.carries_strip() || !self.channels[i] || !e.connected(&tracks[i]) {
                    continue;
                }
                e.enabled = e.target.map_or(!solo || downstream[i], |j| {
                    downstream[j] |= downstream[i] && audible[j];
                    self.sources[j] || (downstream[i] && audible[j])
                });
            }
        }
        self.include_keys(tracks);
    }

    fn include_keys(&mut self, tracks: &[Track]) {
        self.required.clone_from(&self.channels);
        self.required_inserts.fill(0);
        let mut keys = vec![false; tracks.len()];
        let mut nodes = vec![false; self.controls.inputs.len()];
        let mut post = vec![false; self.controls.faders.len()];
        for (i, pass) in passes(&self.order, &self.controls.passes).rev() {
            if pass == Pass::Node {
                if nodes[i] {
                    for &(from, _) in &self.controls.inputs[i] {
                        nodes[from] = true;
                    }
                    if let Some((track, after)) = self.controls.detectors[i]
                        && !tracks[track].mute
                    {
                        post[track] |= after;
                        self.required[track] = true;
                        self.required_inserts[track] = tracks[track].inserts.len();
                        if !self.channels[track] {
                            keys[track] = true;
                            self.sources[track] = true;
                        }
                    }
                }
                continue;
            }
            for e in &mut self.edges[i] {
                if !pass.carries(&tracks[i], e) {
                    continue;
                }
                if e.part_return {
                    // Recompute after stem isolation and key admission. Even a
                    // muted owner may have to run its first insert for a part.
                    e.enabled =
                        e.connected(&tracks[i]) && e.target.is_some_and(|j| self.sources[j]);
                    self.required[i] |= e.enabled;
                } else if !tracks[i].mute
                    && let Some(j) = e.target
                    && e.connected(&tracks[i])
                    && (if let Some(slot) = e.sidechain {
                        self.required[j]
                            && slot < self.required_inserts[j]
                            && tracks[j].inserts[slot]
                                .device
                                .as_ref()
                                .is_none_or(|d| !d.bypassed)
                    } else {
                        keys[j]
                    })
                {
                    e.enabled = true;
                    self.required[i] = true;
                    if !self.channels[i] {
                        keys[i] = true;
                        self.sources[i] = true;
                    }
                }
                if e.enabled {
                    let end = e.output_bus.map_or(tracks[i].inserts.len(), |(k, _)| k + 1);
                    self.required_inserts[i] = self.required_inserts[i].max(end);
                    if pass == Pass::Post {
                        post[i] = true;
                    }
                }
            }
            if pass == Pass::Post && post[i] {
                for &(from, _) in &self.controls.faders[i] {
                    nodes[from] = true;
                }
            }
        }
    }

    /// Keep only active main paths that cross the requested strip. A sidechain
    /// may still need a source whose dry route must stay disconnected.
    pub fn isolate(&mut self, tracks: &[Track], target: usize, through_master: bool) {
        let mut upstream = vec![false; tracks.len()];
        let mut downstream = vec![false; tracks.len()];
        upstream[target] = self.channels[target];
        for &i in self.order.iter().rev() {
            upstream[i] |= self.edges[i]
                .iter()
                .any(|e| e.enabled && e.carries_strip() && e.target.is_some_and(|j| upstream[j]));
        }
        downstream[target] = through_master && self.channels[target];
        for &i in &self.order {
            for e in &mut self.edges[i] {
                e.enabled &= e.carries_strip()
                    && self.channels[i]
                    && (downstream[i] || (upstream[i] && e.target.is_some_and(|j| upstream[j])));
                if downstream[i]
                    && e.enabled
                    && let Some(j) = e.target
                {
                    downstream[j] = true;
                }
            }
            self.sources[i] &= upstream[i];
            self.channels[i] = upstream[i] || downstream[i];
        }
        if !through_master {
            self.outputs[target] = None;
            self.edges[target][0] = Edge {
                send: None,
                target: None,
                sidechain: None,
                input_bus: 0,
                output_bus: None,
                part_return: false,
                delay_frames: 0,
                enabled: self.channels[target],
            };
            self.latency_frames = self.timing[target].output_latency;
        }
        self.include_keys(tracks);
    }
}
