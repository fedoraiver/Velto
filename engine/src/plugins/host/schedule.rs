//! Resolve linked axes, transforms, IDs and interpolation on the plan owner.
//! Each stage receives the timeline at its own input, before its native delay.
use super::{
    Group, Project,
    shared::{Block, POINTS, Point},
};
use crate::model::curves::{PreparedLane, Target};
use std::collections::BTreeMap;

const MAX_LANES: usize = 32;
pub(super) const BUDGET: usize = 500_000;
const DENSE: &str = "Plugin automation exceeds 500000 prepared points. Simplify the curves.";

#[derive(Default)]
pub(crate) struct Schedule {
    // Applies only when presenting the whole group's reply. Stage input
    // clocks below accumulate only the native delays of preceding stages.
    pub(super) pipeline_frames: usize,
    stages: Vec<Stage>,
}

struct Stage {
    discrete: bool,
    latency: usize,
    lanes: Vec<Lane>,
}

struct Lane {
    id: u32,
    points: Vec<(u64, f64)>,
}

impl Lane {
    fn compile(
        p: &Project,
        rate: f64,
        source: &PreparedLane<'_>,
        param: &super::Param,
        budget: &mut usize,
    ) -> Result<Self, String> {
        let frame = |beat| p.frame_at(beat, rate);
        let at = |beat| source.at(beat).unwrap_or(param.value);
        let mut cuts = vec![(0, 0.)];
        for (instance, shape) in source.global() {
            if cuts.len() + shape.points.len() + 3 > *budget {
                return Err(DENSE.into());
            }
            let end = instance.start + instance.length;
            cuts.push((frame(instance.start), instance.start));
            for point in &shape.points {
                let beat = instance.project_beat(shape, point.beat);
                cuts.push((frame(beat), beat));
            }
            cuts.push((frame(end), end));
            cuts.push((frame(end) + 1, p.beat_at_frame(frame(end) + 1, rate)));
        }
        // A short tempo excursion or a new denominator can fall between
        // interpolation probes. Treat each active map edge as an exact cut.
        for beat in p
            .time_map
            .tempos
            .iter()
            .map(|t| t.beat)
            .chain(p.time_map.meters.iter().map(|m| m.beat))
        {
            if source.at(beat).is_some() {
                if cuts.len() >= *budget {
                    return Err(DENSE.into());
                }
                cuts.push((frame(beat), beat));
            }
        }
        cuts.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.total_cmp(&a.1)));
        cuts.dedup_by_key(|c| c.0);
        let mut result = Self {
            id: param.id,
            points: vec![],
        };
        for (i, &(start, beat)) in cuts.iter().enumerate() {
            result.push(start, at(beat), budget)?;
            if let Some(&(next, _)) = cuts.get(i + 1)
                && next > start + 1
            {
                let sample = |f| at(p.beat_at_frame(f, rate));
                // Keep a hold or a base-value change on the exact frame.
                result.split(&sample, start, at(beat), next - 1, sample(next - 1), budget)?;
            }
        }
        Ok(result)
    }

    fn push(&mut self, frame: u64, value: f64, budget: &mut usize) -> Result<(), String> {
        *budget = budget.checked_sub(1).ok_or(DENSE)?;
        if !(0.0..=1.0).contains(&value) {
            return Err("Invalid normalized plugin automation value".into());
        }
        self.points.push((frame, value));
        Ok(())
    }

    fn split(
        &mut self,
        at: &impl Fn(u64) -> f64,
        start: u64,
        a: f64,
        end: u64,
        b: f64,
        budget: &mut usize,
    ) -> Result<(), String> {
        let width = end - start;
        if width > 1
            && (1..=3).any(|k| {
                let d = (width * k / 4).max(1);
                (at(start + d) - (a + (b - a) * d as f64 / width as f64)).abs() > 0.00001
            })
        {
            let mid = start + width / 2;
            let v = at(mid);
            self.split(at, start, a, mid, v, budget)?;
            self.split(at, mid, v, end, b, budget)
        } else {
            self.push(end, b, budget)
        }
    }

    fn value(&self, frame: u64) -> f64 {
        let i = self.points.partition_point(|&(f, _)| f <= frame);
        let (f, a) = self.points[i - 1];
        self.points.get(i).map_or(a, |&(end, b)| {
            a + (b - a) * (frame - f) as f64 / (end - f) as f64
        })
    }

    fn send(
        &self,
        block: &mut Block,
        stage: usize,
        first: u64,
        frames: usize,
        discrete: bool,
    ) -> bool {
        let mut emit = |offset: usize, value: f64| {
            let Some(point) = block.changes.get_mut(block.points as usize) else {
                return false;
            };
            *point = Point {
                id: self.id,
                offset: offset as u16,
                stage: stage as u16,
                value,
            };
            block.points += 1;
            true
        };
        // VST2 and CLAP values have no interpolation contract. Submit the
        // prepared lane at each offset within the existing packet budget.
        if discrete {
            return (0..frames).all(|offset| emit(offset, self.value(first + offset as u64)));
        }
        if !emit(0, self.value(first)) {
            return false;
        }
        if frames == 1 {
            return true;
        }
        let last = first + frames as u64 - 1;
        let begin = self.points.partition_point(|&(f, _)| f <= first);
        for &(frame, value) in &self.points[begin..] {
            if frame >= last {
                break;
            }
            if !emit((frame - first) as usize, value) {
                return false;
            }
        }
        emit(frames - 1, self.value(last))
    }
}

impl Schedule {
    #[cfg(test)]
    pub(crate) fn metadata(delays: &[usize]) -> Self {
        Self {
            pipeline_frames: 0,
            stages: delays
                .iter()
                .map(|&latency| Stage {
                    discrete: false,
                    latency,
                    lanes: vec![],
                })
                .collect(),
        }
    }
    pub(super) fn prepare(
        p: &Project,
        group: &Group,
        pipeline_frames: usize,
        lanes: &BTreeMap<&str, PreparedLane<'_>>,
        budget: &mut usize,
    ) -> Result<Self, String> {
        let mut stages = vec![];
        let mut latency = 0;
        let mut count = 0;
        for (device, info) in group.chain.devices.iter().zip(&group.worker.infos) {
            let mut automation = vec![];
            for (&address, lane) in lanes {
                let Some(Target::Plugin {
                    format,
                    instance,
                    param_id,
                    ..
                }) = Target::parse(address)
                else {
                    continue;
                };
                if instance != device.instance {
                    continue;
                }
                if format != device.format {
                    return Err("Plugin parameter format mismatch".into());
                }
                count += 1;
                if count > MAX_LANES {
                    return Err("Use at most 32 automated parameters per plugin worker".into());
                }
                let param = info
                    .parameters
                    .iter()
                    .find(|p| p.id == param_id && p.automatable)
                    .ok_or_else(|| {
                        format!("Missing or non-automatable plugin parameter '{address}'")
                    })?;
                automation.push(Lane::compile(p, group.rate.into(), lane, param, budget)?);
            }
            stages.push(Stage {
                discrete: matches!(
                    device.format,
                    super::PluginFormat::Vst2
                        | super::PluginFormat::Clap
                        | super::PluginFormat::Auv2
                        | super::PluginFormat::Auv3
                ),
                latency,
                lanes: automation,
            });
            latency += info.latency_frames;
        }
        Ok(Self {
            pipeline_frames,
            stages,
        })
    }

    pub(crate) fn delays(&self) -> impl Iterator<Item = usize> + '_ {
        self.stages.iter().map(|s| s.latency)
    }

    // At most one point per lane per sample. If many discontinuities coincide,
    // the caller retries once with a fragment guaranteed to fit the packet.
    pub(crate) fn fill(&self, block: &mut Block, frames: usize) -> bool {
        block.points = 0;
        for (i, stage) in self.stages.iter().enumerate() {
            let context = block.contexts[i];
            for lane in &stage.lanes {
                if !lane.send(
                    block,
                    i,
                    context.project as u64,
                    if context.playing != 0 { frames } else { 1 },
                    stage.discrete,
                ) {
                    return false;
                }
            }
        }
        true
    }

    pub(crate) const SAFE_FRAMES: usize = POINTS / MAX_LANES;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dense_parameter_fragments_split_without_truncating_offsets() {
        let lanes = (0..MAX_LANES)
            .map(|id| Lane {
                id: id as u32,
                points: (0..128).map(|f| (f, (f % 2) as f64)).collect(),
            })
            .collect();
        let schedule = Schedule {
            pipeline_frames: 0,
            stages: vec![Stage {
                discrete: false,
                latency: 0,
                lanes,
            }],
        };
        let mut b = Block::default();
        b.contexts[0].playing = 1;
        assert!(!schedule.fill(&mut b, 128));
        assert!(schedule.fill(&mut b, Schedule::SAFE_FRAMES));
        assert_eq!(b.points as usize, POINTS);
        for (i, p) in b.changes.iter().enumerate() {
            assert_eq!(p.id as usize, i / Schedule::SAFE_FRAMES);
            assert_eq!(p.offset as usize, i % Schedule::SAFE_FRAMES);
            assert_eq!(p.value, (i % 2) as f64);
        }
    }
}
