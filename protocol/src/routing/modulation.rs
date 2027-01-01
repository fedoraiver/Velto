//! Split a controlled strip at its fader. Forward traversal aligns audio and
//! controls. Reverse traversal admits only detectors used by a retained tap.
use super::{Edge, Project, StripTiming, Tap, Track};
use crate::modulation::{Plan, Source, Step, Tap as DetectorTap, Target};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Pass {
    Whole,
    Pre,
    Post,
    Node,
}

impl Pass {
    pub(super) fn carries(self, track: &Track, edge: &Edge) -> bool {
        self == Self::Whole || (self == Self::Post) == edge.post(track)
    }
}

impl Edge {
    pub(super) fn post(&self, track: &Track) -> bool {
        self.send.is_none_or(|k| track.sends[k].tap == Tap::Post)
    }
}

#[derive(Debug, Default)]
pub(super) struct Controls {
    pub plan: Option<Plan>,
    pub passes: Vec<(usize, Pass)>,
    pub detectors: Vec<Option<(usize, bool)>>,
    pub inputs: Vec<Vec<(usize, usize)>>,
    pub faders: Vec<Vec<(usize, usize)>>,
    pub latency: Vec<usize>,
    pub detector_delay: Vec<usize>,
    pub link_delay: Vec<usize>,
}

impl Controls {
    pub fn compile(p: &Project) -> Result<Self, String> {
        let patch = &p.modulation;
        if patch.nodes.is_empty() && patch.connections.is_empty() {
            return Ok(Self::default());
        }
        let plan = patch.plan(p)?;
        let n = patch.nodes.len();
        let mut result = Self {
            detectors: patch
                .nodes
                .iter()
                .map(|node| match &node.source {
                    Source::Lfo { .. } => None,
                    Source::Envelope { track, tap, .. } => {
                        let i = p.tracks.iter().position(|t| &t.id == track).unwrap();
                        Some((i, *tap == DetectorTap::Post))
                    }
                })
                .collect(),
            inputs: vec![vec![]; n],
            faders: vec![vec![]; p.tracks.len()],
            latency: vec![0; n],
            detector_delay: vec![0; n],
            link_delay: vec![0; plan.links.len()],
            ..Default::default()
        };
        for (k, (from, target)) in plan.links.iter().copied().enumerate() {
            // Bypassed links still participate in plan's cycle check.
            if patch.connections[k].amount() != 0. {
                let inputs = match target {
                    Target::Node(i, _) => &mut result.inputs[i],
                    Target::Track(i, _) => &mut result.faders[i],
                };
                inputs.push((from, k));
            }
        }
        for level in &plan.levels {
            for &i in &level.tracks {
                let pass = if result.faders[i].is_empty() {
                    Pass::Whole
                } else {
                    Pass::Pre
                };
                result.passes.push((i, pass));
            }
            for &step in &level.steps {
                match step {
                    Step::Node(i) => result.passes.push((i, Pass::Node)),
                    Step::Fader(i) if !result.faders[i].is_empty() => {
                        result.passes.push((i, Pass::Post))
                    }
                    _ => {}
                }
            }
        }
        result.plan = Some(plan);
        Ok(result)
    }

    pub fn align(&mut self, i: usize, pass: Pass, strips: &mut [StripTiming]) -> usize {
        let (base, links) = if pass == Pass::Node {
            let detector = self.detectors[i].map_or(0, |(track, post)| {
                let strip = &strips[track];
                strip.output_latency - if post { 0 } else { strip.fader_delay }
            });
            (detector, &self.inputs[i])
        } else {
            (strips[i].output_latency, &self.faders[i])
        };
        let at = links
            .iter()
            .fold(base, |at, &(from, _)| at.max(self.latency[from]));
        let mut frames = 0;
        if pass == Pass::Node {
            self.latency[i] = at;
            if self.detectors[i].is_some() {
                self.detector_delay[i] = at - base;
                frames += at - base;
            }
        } else {
            strips[i].fader_delay = at - base;
            strips[i].output_latency = at;
            frames += at - base;
        }
        for &(from, link) in links {
            self.link_delay[link] = at - self.latency[from];
            frames += self.link_delay[link];
        }
        frames
    }
}
