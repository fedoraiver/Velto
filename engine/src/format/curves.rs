use super::{HashMap, Parsed, Reader};
use crate::model::{Project, curves::*};

#[derive(Default)]
pub(super) struct Pending {
    points: HashMap<String, Vec<CurvePoint>>,
    last_line: usize,
}

fn chain(r: &mut Reader) -> Parsed<Vec<CurveStage>> {
    use CurveEffect::*;
    let mut stages = Vec::new();
    while r.more() {
        if r.word("stage")? != "stage" || stages.len() >= MAX_STAGES {
            return Err("Expected up to 16 curve stages.".into());
        }
        let id = r.id()?;
        let enabled = match r.word("stage state")? {
            "on" => true,
            "off" => false,
            _ => return Err("Use on or off for a curve stage.".into()),
        };
        let effect = match r.word("stage operation")? {
            "loop" => Loop {
                cycles: r.number("Cycles", 2, 256)?,
            },
            "offset" => Offset {
                amount: r.number("Offset", -1., 1.)?,
            },
            "invert" => Invert,
            "strength" => Strength {
                factor: r.number("Strength", 0., 8.)?,
            },
            "smooth" => Smooth {
                amount: r.number("Smoothing", 0., 1.)?,
            },
            "quantize_time" => QuantizeTime {
                beats: r.number("Grid beats", 1e-9, 131072.)?,
            },
            "quantize_value" => QuantizeValue {
                step: r.number("Grid step", 1e-9, 1.)?,
            },
            _ => return Err("Unknown curve stage operation.".into()),
        };
        stages.push(CurveStage {
            id,
            enabled,
            effect,
        });
    }
    Ok(stages)
}

impl Pending {
    pub(super) fn read(
        &mut self,
        r: &mut Reader,
        kind: &str,
        curves: &mut Curves,
        count: &mut usize,
    ) -> Parsed<()> {
        self.last_line = r.at;
        match kind {
            "curve_source" => {
                curves.sources.push(CurveSource {
                    id: r.id()?,
                    length: r.number("Source length", 0., 131072.)?,
                    points: Vec::new(),
                });
            }
            "curve_preset" => {
                curves.presets.push(CurvePreset {
                    id: r.id()?,
                    chain: chain(r)?,
                });
            }
            "curve_instance" => {
                let id = r.id()?;
                let source = r.id()?;
                let (start, length, note_id) = if r.rest.split_whitespace().next() == Some("note") {
                    r.word("note")?;
                    (0., 0., Some(r.word("note occurrence ID")?.to_owned()))
                } else {
                    (
                        r.number("Instance start", 0., 131072.)?,
                        r.number("Instance length", 0., 131072.)?,
                        None,
                    )
                };
                let target = r.word("curve target")?.to_owned();
                let transform = CurveTransform {
                    id: r.id()?,
                    from: r.number("Native range start", -8192., f64::MAX)?,
                    to: r.number("Native range end", -8192., f64::MAX)?,
                };
                let link = if r.rest.split_whitespace().next() == Some("link") {
                    r.word("link")?;
                    let axis = match r.word("linked axis")? {
                        "time" => SharedAxis::Time,
                        "value" => SharedAxis::Value,
                        _ => return Err("Choose time or value for a linked axis.".into()),
                    };
                    Some(AxisLink {
                        axis,
                        driver: r.id()?,
                    })
                } else {
                    None
                };
                curves.instances.push(CurveInstance {
                    link,
                    note_id,
                    id,
                    source,
                    start,
                    length,
                    target,
                    transform,
                    chain: chain(r)?,
                });
            }
            "curve_point" => {
                *count += 1;
                if *count > MAX_POINTS {
                    return Err("Project exceeds the limit of 20,000 automation points.".into());
                }
                let source = r.id()?;
                let id = r.id()?;
                let beat = r.number("Point beat", 0., 131072.)?;
                let value = r.number("Shape value", 0., 1.)?;
                let curve = match r.word("interpolation")? {
                    "linear" => Interpolation::Linear,
                    "hold" => Interpolation::Hold,
                    "bezier" => Interpolation::Bezier,
                    _ => return Err("Use linear, hold or bezier for interpolation.".into()),
                };
                let handles = if curve == Interpolation::Bezier {
                    let mut handle = || -> Parsed<_> {
                        Ok([
                            r.number("Handle beat", 0., 131072.)?,
                            r.number("Handle value", 0., 1.)?,
                        ])
                    };
                    Some([handle()?, handle()?])
                } else {
                    None
                };
                let (mut incoming, mut step_value, mut midi) = (None, None, None);
                while r.more() {
                    match r.word("point option")? {
                        "incoming" if incoming.is_none() => {
                            incoming = Some(r.number("Incoming value", 0., 1.)?)
                        }
                        "step" if step_value.is_none() => {
                            step_value = Some(r.number("Held value", 0., 1.)?)
                        }
                        "midi" if midi.is_none() => {
                            let order = r.number("MIDI event order", 0, u32::MAX)?;
                            let mut before = Vec::new();
                            while r.more() && r.rest.split_whitespace().next() == Some("before") {
                                r.word("before")?;
                                *count += 1;
                                if *count > MAX_POINTS {
                                    return Err("Too many MIDI control events.".into());
                                }
                                before.push((
                                    r.number("Earlier MIDI order", 0, u32::MAX)?,
                                    r.number("Earlier MIDI value", 0., 1.)?,
                                ));
                            }
                            midi = Some(MidiSequence { order, before });
                        }
                        _ => return Err("Unknown or duplicate curve point option.".into()),
                    }
                }
                self.points.entry(source).or_default().push(CurvePoint {
                    id,
                    beat,
                    value,
                    curve,
                    handles,
                    incoming,
                    step_value,
                    midi,
                });
            }
            _ => unreachable!(),
        }
        Ok(())
    }

    pub(super) fn resolve(mut self, r: &mut Reader, project: &mut Project) -> Parsed<()> {
        if self.last_line == 0 {
            return Ok(());
        }
        r.at = self.last_line;
        for source in &mut project.curves.sources {
            source.points = self.points.remove(&source.id).unwrap_or_default();
            source.points.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        }
        if let Some(id) = self.points.keys().next() {
            return Err(format!("Unknown curve source '{id}'."));
        }
        project.curves.follow_notes(&project.tracks)?;
        project.curves.validate(project)
    }
}
