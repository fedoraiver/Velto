//! Parsed values omit comments, unplaced patterns and plugin checkpoints.
//! Compare the original rows outside the grant, independent of line numbers.
use super::*;
use crate::model::source::word;

#[derive(Default)]
struct Owners<'a> {
    patterns: BTreeMap<&'a str, bool>,
    shapes: BTreeMap<&'a str, bool>,
    instances: BTreeMap<&'a str, bool>,
    devices: BTreeMap<&'a str, bool>,
    macros: BTreeMap<&'a str, bool>,
}

impl<'a> Owners<'a> {
    // A shared declaration is writable only if every user on both sides
    // is covered. Detaching a placement must not change this decision.
    fn include(&mut self, scope: &DeltaScope<'_>, project: &'a Project) {
        for control in &project.parameter_macros {
            let covered = (scope.grant.global() || !control.targets.is_empty())
                && control.targets.iter().all(|target| {
                    if target.address.starts_with("plugin:") {
                        scope.plugins && scope.grant.global()
                    } else {
                        scope.grant.parameter(project, &target.address).is_ok()
                    }
                });
            *self.macros.entry(&control.id).or_insert(true) &= covered;
        }
        for track in &project.tracks {
            let covered = scope.grant.covers(&track.id);
            for clip in track.all_clips().filter(|clip| clip.media.is_none()) {
                *self.patterns.entry(&clip.pattern).or_insert(true) &= covered;
            }
        }
        for (track, _, _, device) in project.plugin_devices() {
            *self.devices.entry(&device.instance_id).or_insert(true) &=
                scope.grant.covers(&track.id);
        }
        let sources: BTreeMap<_, _> = project
            .curves
            .instances
            .iter()
            .map(|i| (i.id.as_str(), i.source.as_str()))
            .collect();
        for instance in &project.curves.instances {
            let covered = scope.curve_target(project, &instance.target).is_ok();
            *self.instances.entry(&instance.id).or_insert(true) &= covered;
            *self.shapes.entry(&instance.source).or_insert(true) &= covered;
            if let Some(link) = &instance.link
                && let Some(&source) = sources.get(link.driver.as_str())
            {
                *self.shapes.entry(source).or_insert(true) &= covered;
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Block<'a> {
    Project,
    Vca,
    Track(&'a str),
    Pattern(&'a str),
}

impl DeltaScope<'_> {
    pub(in crate::session::participants) fn check_source_rows(
        &self,
        before: &Project,
        original: &str,
        after: &Project,
        candidate: &str,
    ) -> Outcome<()> {
        if self.structure && self.files && self.plugins {
            return Ok(());
        }
        let mut owners = Owners::default();
        owners.include(self, before);
        owners.include(self, after);
        require(
            self.protected_rows(&owners, original)
                .eq(self.protected_rows(&owners, candidate)),
        )
    }

    // Both inputs have already passed the project parser. Use its tokenizer
    // for adjacent comments and keep the entire raw line, including CRLF.
    fn protected_rows<'a>(
        &self,
        owners: &Owners<'_>,
        source: &'a str,
    ) -> impl Iterator<Item = (Block<'a>, &'a str)> {
        let mut block = Block::Project;
        let global = self.grant.global();
        source.split_inclusive('\n').filter_map(move |raw| {
            let line = raw.trim_start();
            let kind = word(line);
            let rest = line[kind.len()..].trim_start();
            let id = word(rest);
            match kind {
                "vca" => block = Block::Vca,
                "track" => block = Block::Track(id),
                "pattern" => block = Block::Pattern(id),
                _ => {}
            }
            let owner = block;
            if kind == "end" {
                block = Block::Project;
            }
            let allowed = match owner {
                Block::Track(track) => {
                    self.grant.covers(track)
                        && match kind {
                            "mix_uid" | "output" | "insert" => self.structure,
                            "solo" => global,
                            "send" => rest.split_whitespace().nth(2).is_some_and(|target| {
                                self.grant
                                    .covers(target.split(':').next().unwrap_or_default())
                            }),
                            _ => true,
                        }
                }
                Block::Pattern(pattern) => owners.patterns.get(pattern).copied().unwrap_or(global),
                Block::Vca => global && (matches!(kind, "vca" | "point") || self.structure),
                Block::Project => match kind {
                    "modulation" => global,
                    "" | "curve_preset" => global,
                    "media" => self.structure && self.files,
                    "plugin_device" | "instrument_part" => self.structure && self.plugins,
                    "plugin_state" => global && self.plugins,
                    "parameter_macro" => owners.macros.get(id) == Some(&true),
                    "macro_target" => self.structure && owners.macros.get(id) == Some(&true),
                    "instrument_key" => self.plugins && owners.devices.get(id) == Some(&true),
                    "curve_instance" => owners.instances.get(id) == Some(&true),
                    "curve_source" | "curve_point" => {
                        owners.shapes.get(id).copied().unwrap_or(global)
                    }
                    _ => self.structure,
                },
            };
            (!allowed).then_some((owner, raw))
        })
    }
}
