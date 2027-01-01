//! Resolve the requested fields once. A relative move must fit every member.
use super::{Edit, HashSet, Link, Project, Text, Track, TrackGroup, property};
use crate::{
    api::{Command, ParameterValue, TrackAction},
    edit::parameters::{declares_solo, switches},
    model::parameters::Parameter,
};

#[derive(Clone, Copy, Default, PartialEq)]
pub(in super::super) struct Mix {
    pub mute: Option<bool>,
    pub solo: Option<bool>,
    pub gain: Option<f32>,
    pub pan: Option<f32>,
}

impl Mix {
    pub(in super::super) fn parameter(
        parameter: Parameter,
        value: &ParameterValue,
    ) -> Result<Self, String> {
        if !parameter.definition().accepts(value) {
            return Err(format!("Invalid type or range for {}.", parameter.key()));
        }
        let mut edit = Self::default();
        match (parameter, value) {
            (Parameter::Mute, ParameterValue::Switch(b)) => edit.mute = Some(*b),
            (Parameter::Solo, ParameterValue::Switch(b)) => edit.solo = Some(*b),
            (Parameter::Gain, _) => edit.gain = Some(value.number().unwrap() as f32),
            (Parameter::Pan, _) => edit.pan = Some(value.number().unwrap() as f32),
            _ => return Err(format!("Invalid type or range for {}.", parameter.key())),
        }
        Ok(edit)
    }

    fn linked(self, group: &TrackGroup) -> Self {
        Self {
            mute: self.mute.filter(|_| group.links(Link::Mute)),
            solo: self.solo.filter(|_| group.links(Link::Solo)),
            gain: self.gain.filter(|_| group.links(Link::Gain)),
            pan: self.pan.filter(|_| group.links(Link::Pan)),
        }
    }

    fn relative(self, anchor: &Track, peer: &Track) -> Self {
        // Avoid cancellation when the anchor moves from a very low gain.
        let shifted =
            |value, from, to| (f64::from(to) + (f64::from(value) - f64::from(from))) as f32;
        Self {
            gain: self.gain.map(|v| shifted(v, anchor.gain_db, peer.gain_db)),
            pan: self.pan.map(|v| shifted(v, anchor.pan, peer.pan)),
            ..self
        }
    }

    fn write(self, source: &mut String, line: usize, track: &Track) -> Result<(), String> {
        switches(source, line, track, self.mute, self.solo)?;
        for (param, value, old) in [
            (Parameter::Gain, self.gain, track.gain_db),
            (Parameter::Pan, self.pan, track.pan),
        ] {
            if let Some(value) = value {
                if !param.range().unwrap().contains(&f64::from(value)) {
                    return Err(format!(
                        "{} out of range for track '{}'.",
                        param.key(),
                        track.id
                    ));
                }
                if value != old {
                    property(source, Some(line), param.key(), &value.to_string());
                }
            }
        }
        Ok(())
    }

    fn patch(self, text: &mut Text, track: &Track) -> Result<(), String> {
        let range = track.line..text.end(track.line) + 1;
        let mut block = text.lines[range.clone()].concat();
        self.write(&mut block, 1, track)?;
        text.patches.push((range, block));
        Ok(())
    }

    pub(in super::super) fn apply(
        self,
        project: &Project,
        source: &str,
        anchor: &Track,
    ) -> Result<Edit, String> {
        if self == Self::default() {
            return Err("Specify at least one mix parameter.".into());
        }
        if let Some(group) = project.track_group(&anchor.id) {
            let linked = self.linked(group);
            if linked != Self::default() {
                let mut text = Text::new(source, project);
                self.patch(&mut text, anchor)?;
                let mut pending: HashSet<_> = group.tracks.iter().map(String::as_str).collect();
                pending.remove(anchor.id.as_str());
                for peer in &project.tracks {
                    if pending.remove(peer.id.as_str()) {
                        linked.relative(anchor, peer).patch(&mut text, peer)?;
                    }
                }
                if !pending.is_empty() {
                    return Err("Unknown track group member.".into());
                }
                return Ok(text.finish(None));
            }
        }
        let mut source = source.to_owned();
        self.write(&mut source, anchor.line, anchor)?;
        Ok(Edit {
            source,
            select: None,
        })
    }
}

/// A consecutive clear batch still has independent mute and solo targets.
pub(crate) fn clear_switches(
    project: &Project,
    source: &str,
    tracks: &[&str],
) -> Result<Edit, String> {
    let mut targets: HashSet<_> = tracks.iter().copied().collect();
    let mut mute: HashSet<&String> = HashSet::new();
    let mut solo: HashSet<&String> = HashSet::new();
    for group in &project.track_groups {
        if group.tracks.iter().any(|id| targets.contains(id.as_str())) {
            if group.links(Link::Mute) {
                mute.extend(&group.tracks);
            }
            if group.links(Link::Solo) {
                solo.extend(&group.tracks);
            }
        }
    }
    let mut text = Text::new(source, project);
    for track in &project.tracks {
        let both = targets.remove(track.id.as_str());
        let edit = Mix {
            mute: (track.mute && (both || mute.contains(&track.id))).then_some(false),
            solo: (track.solo && (both || solo.contains(&track.id))).then_some(false),
            ..Default::default()
        };
        if edit != Mix::default() {
            edit.patch(&mut text, track)?;
        }
    }
    if !targets.is_empty() {
        return Err("Unknown track.".into());
    }
    Ok(text.finish(None))
}

/// Additional checks for implicit writes. The caller still checks the anchor,
/// action capabilities, explicit solo writes and global structure permission.
pub(crate) fn permitted(
    project: &Project,
    source: &str,
    command: &Command,
    global: bool,
    covers: impl Fn(&str) -> bool,
) -> bool {
    if global || project.track_groups.is_empty() {
        return true;
    }
    let (id, mix) = match command {
        Command::EditTrack(edit) if edit.action == TrackAction::Update && edit.color.is_some() => {
            return edit
                .track
                .as_deref()
                .and_then(|id| project.track_group(id))
                .filter(|g| g.links(Link::Color))
                .is_none_or(|g| g.tracks.iter().all(|id| covers(id)));
        }
        Command::SetTrack {
            track,
            mute,
            solo,
            gain,
            pan,
            ..
        } => (
            track.as_str(),
            Mix {
                mute: *mute,
                solo: *solo,
                gain: *gain,
                pan: *pan,
            },
        ),
        Command::SetParameter {
            address,
            value,
            record_at: None,
            ..
        } => {
            let Some((track, parameter)) = Parameter::resolve(project, address) else {
                return true;
            };
            let Ok(mix) = Mix::parameter(parameter, value) else {
                // The regular editor rejects invalid parameter writes.
                return true;
            };
            (track.id.as_str(), mix)
        }
        _ => return true,
    };
    let Some(group) = project.track_group(id) else {
        return true;
    };
    let linked = mix.linked(group);
    if linked == Mix::default() {
        return true;
    }
    if linked.solo.is_some() || !group.tracks.iter().all(|id| covers(id)) {
        return false;
    }
    // Muting a soloed peer implicitly changes global solo state.
    linked.mute.is_none_or(|value| {
        !project.tracks.iter().any(|peer| {
            peer.mute != value && group.contains(&peer.id) && declares_solo(source, peer)
        })
    })
}
