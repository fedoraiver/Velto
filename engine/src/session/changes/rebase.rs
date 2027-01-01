//! Build a candidate from one actor's draft and two shared snapshots. There is
//! no session, transaction history or publication step in this operation.
use super::{Document, Outcome, Patch, Project, Rows, blocked, effects::Effects, format};
use crate::model::curves::Target;
use std::collections::HashSet;

fn project(doc: &Document) -> Outcome<&Project> {
    doc.project
        .as_ref()
        .filter(|_| doc.error.is_none())
        .ok_or_else(|| blocked("Draft merging requires three valid project snapshots."))
}

fn index(doc: &Document) -> Outcome<Rows<'_>> {
    Rows::read(doc, true)
        .ok_or_else(|| blocked("The project contains ambiguous object identities or dependencies."))
}

// Patch normally restores its first argument. Reverse the inputs so each
// branch can be replayed from the common base, including comments and spacing.
fn forward(
    base: &Document,
    original: &Rows<'_>,
    branch: &Document,
    rows: &Rows<'_>,
) -> Outcome<Patch> {
    let patch = Patch::between(rows, original);
    if patch.effects.objects.is_empty()
        || patch.apply(&base.source, original).as_deref() != Ok(branch.source.as_str())
    {
        return Err(blocked(
            "The project edits cannot be mapped to stable objects without losing text.",
        ));
    }
    Ok(patch)
}

// The row index cannot establish independence across changes to the track
// hierarchy, routing graph, frozen material or device bindings.
fn structural(effects: &Effects) -> Option<&str> {
    if effects.blocked.is_some() {
        return Some("project boundaries or frozen placements");
    }
    effects.objects.iter().find_map(|key| {
        let mut parts = key.split(':');
        match parts.next()? {
            "track" => match parts.nth(1) {
                None
                | Some("track_version" | "mix_uid" | "output" | "send" | "insert" | "solo") => {
                    Some(key.as_str())
                }
                _ => None,
            },
            "macro" | "macro_target" => Some(key.as_str()),
            "mix_snapshot" | "mix_track" | "track_group" => Some(key.as_str()),
            "modulation" | "vca" | "vca_member" => Some(key.as_str()),
            "plugin" | "instrument_part" | "instrument_key" => Some(key.as_str()),
            _ => None,
        }
    })
}

// A note-bound curve reads only its own event. A velocity lane without a
// binding can affect every note on the track. Instrument parts can also share
// inputs across tracks even when no routing or device rows changed.
fn track_inputs(project: &Project, changed: &Effects, related: &mut Effects) {
    if project.instrument_parts.is_empty()
        && !project.curves.instances.iter().any(|curve| {
            curve.note_id.is_none()
                && matches!(Target::parse(&curve.target), Some(Target::Velocity { .. }))
        })
    {
        return;
    }
    let mut inputs = HashSet::new();
    for track in &project.tracks {
        if track.all_clips().any(|clip| {
            let pattern = format!("pattern:{}", clip.pattern);
            changed.objects.contains(&format!("clip:{}", clip.uid))
                || changed.objects.contains(&pattern)
                || changed.members.contains(&pattern)
        }) {
            inputs.insert(track.id.as_str());
            related.reads.insert(format!("track:{}:velocity", track.id));
        }
    }
    for part in &project.instrument_parts {
        let track = format!("track:{}", part.track);
        if inputs.contains(part.track.as_str())
            || changed.reads.contains(&track)
            || related.reads.contains(&track)
        {
            related.objects.insert(format!("plugin:{}", part.instance));
        }
    }
}

// A snapshot can change an input without editing its consumer's source row.
// Resolve those consumers on both sides of each delta, including removed uses.
fn dependencies(changed: &Effects, versions: [(&Project, &Rows<'_>); 2]) -> Outcome<Effects> {
    let mut related = Effects::default();
    for key in &changed.objects {
        if let Some((track, rest)) = key
            .strip_prefix("track:")
            .and_then(|s| s.split_once(":point:"))
            && let Some((parameter, _)) = rest.split_once(':')
        {
            related.objects.insert(format!("track:{track}:{parameter}"));
        }
    }
    if changed.reads.contains("project:meter")
        || changed
            .objects
            .iter()
            .any(|key| key.starts_with("curve_") || key.starts_with("section:"))
        || !related.objects.is_empty()
    {
        for key in [
            "project:meter",
            "project:time_map",
            "project:tempo",
            "project:bars",
        ] {
            related.reads.insert(key.into());
        }
    }
    for (project, rows) in versions {
        let drivers: HashSet<_> = project
            .curves
            .instances
            .iter()
            .filter(|curve| {
                let source = format!("curve_source:{}", curve.source);
                changed.objects.contains(&source) || changed.members.contains(&source)
            })
            .map(|curve| curve.id.as_str())
            .collect();
        for curve in &project.curves.instances {
            let key = format!("curve_instance:{}", curve.id);
            if !changed.objects.contains(&key)
                && !drivers.contains(curve.id.as_str())
                && !curve
                    .link
                    .as_ref()
                    .is_some_and(|link| drivers.contains(link.driver.as_str()))
            {
                continue;
            }
            let row = rows
                .get(&key)
                .ok_or_else(|| blocked("A curve dependency cannot be resolved."))?;
            related.touch(row, false);
            if curve.note_id.is_none()
                && matches!(Target::parse(&curve.target), Some(Target::Velocity { .. }))
            {
                related.objects.insert(curve.target.clone());
            } else {
                related.reads.insert(curve.target.clone());
            }
        }
        track_inputs(project, changed, &mut related);
    }
    Ok(related)
}

fn review(shared: &Effects, reason: &str) -> (&'static str, String) {
    let keys = shared
        .objects
        .iter()
        .take(4)
        .map(String::as_str)
        .collect::<Vec<_>>();
    blocked(format!(
        "{reason} Review shared changes to {}.",
        keys.join(", ")
    ))
}

pub(in crate::session) fn rebase_draft(
    base: &Document,
    draft: &Document,
    latest: &Document,
) -> Outcome<String> {
    let (original, private, shared) = (project(base)?, project(draft)?, project(latest)?);
    if base.file != draft.file
        || base.file != latest.file
        || original.id != private.id
        || original.id != shared.id
    {
        return Err(blocked("The project identity changed."));
    }
    if draft.source == base.source || draft.source == latest.source {
        return Ok(latest.source.clone());
    }
    if latest.source == base.source {
        return Ok(draft.source.clone());
    }
    let (before, mine, current) = (index(base)?, index(draft)?, index(latest)?);
    let local = forward(base, &before, draft, &mine)?;
    let public = forward(base, &before, latest, &current)?;
    let (a, b) = (&local.effects, &public.effects);
    if let Some(key) = a.overlap(b) {
        return Err(blocked(format!(
            "Draft and shared changes overlap at {key}."
        )));
    }
    if let Some(key) = structural(b) {
        return Err(blocked(format!(
            "Shared changes to {key} require a review of project structure."
        )));
    }
    if structural(a).is_some() {
        return Err(review(
            b,
            "The draft changes project structure and requires its original shared revision.",
        ));
    }
    let local_inputs = dependencies(a, [(original, &before), (private, &mine)])?;
    let public_inputs = dependencies(b, [(original, &before), (shared, &current)])?;
    if let Some(key) = a
        .overlap(&public_inputs)
        .or_else(|| b.overlap(&local_inputs))
        .or_else(|| local_inputs.overlap(&public_inputs))
    {
        return Err(blocked(format!(
            "Draft and shared changes depend on {key}."
        )));
    }
    drop(before);

    // Never return parser diagnostics containing private source or values.
    // Re-index both deltas to catch valid but mis-parented insertions, implicit
    // note renumbering and edits that absorbed neighboring comments.
    let source = local.apply(&latest.source, &current).map_err(blocked)?;
    let combined = format::parse_with_id(&source, &original.id).map_err(|_| {
        review(
            b,
            "The combined edits violate project object or dependency constraints.",
        )
    })?;
    if combined.id != original.id
        || combined.id_persisted != original.id_persisted
        || !Rows::index(&source, &combined, true).is_some_and(|result| {
            local.same_edits(&result, &current) && public.same_edits(&result, &mine)
        })
    {
        return Err(review(
            b,
            "The merge would change object identities, dependencies or untouched text.",
        ));
    }
    Ok(source)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = concat!(
        "velto 1\r\ntitle \"Mix // room\"\r\ntempo 120\r\nmeter 4/4\r\nbars 8\r\n",
        "track a \"Keys\"\r\n  gain\t-6.00// keep\r\n  clip lead 1:1 riff uid home:lead\r\nend\r\n",
        "track b \"Bass\"\r\n  clip low 1:1 bass\r\nend\r\n",
        "pattern riff 1\r\n  note 1:1 C4 1 id one // first\r\n  note 1:3 E4 1 id two\r\nend\r\n",
        "pattern bass 1\r\n  note 1:1 C2 1\r\nend\r\nfinish",
    );

    fn doc(source: &str, revision: u64) -> Document {
        Document {
            file: "memory.velto".into(),
            revision,
            project: Some(format::parse_with_id(source, "temporary").unwrap()),
            source: source.into(),
            error: None,
        }
    }

    fn merge(base: &str, draft: &str, latest: &str) -> Outcome<String> {
        rebase_draft(&doc(base, 1), &doc(draft, 9), &doc(latest, 3))
    }

    fn conflict(base: &str, left: &str, right: &str, key: &str) {
        for (draft, latest) in [(left, right), (right, left)] {
            let (code, reason) = merge(base, draft, latest).unwrap_err();
            assert_eq!(code, "conflict");
            assert!(reason.contains(key), "{reason}");
            assert!(!reason.contains("private text"), "{reason}");
        }
    }

    #[test]
    fn independent_tracks_parameters_and_notes_preserve_exact_text() {
        let mine = |s: &str| s.replace("-6.00", "-4.50").replace("C4 1", "D4 1");
        let theirs = |s: &str| {
            s.replace("  gain", "  pan 0.2\r\n  gain")
                .replace("  clip low", "  // bass\n  gain -9\n  clip low")
                .replace("1:3 E4", "1:2 F4")
        };
        let expected = mine(&theirs(BASE));
        assert_eq!(merge(BASE, &mine(BASE), &theirs(BASE)).unwrap(), expected);
        assert_eq!(merge(BASE, &theirs(BASE), &mine(BASE)).unwrap(), expected);
    }

    #[test]
    fn independent_insertions_can_share_a_gap_and_keep_a_note_deletion() {
        let draft = BASE
            .replace("  clip low", "  pan -0.4\r\n  clip low")
            .replace("  note 1:3 E4 1 id two\r\n", "");
        let latest = BASE
            .replace("  clip low", "  mute true\r\n  clip low")
            .replace("C4 1", "G4 1");
        let expected = latest
            .replace("  clip low", "  pan -0.4\r\n  clip low")
            .replace("  note 1:3 E4 1 id two\r\n", "");
        assert_eq!(merge(BASE, &draft, &latest).unwrap(), expected);
    }

    #[test]
    fn overlapping_object_or_inline_comment_blocks_the_entire_draft() {
        let draft = BASE.replace("-6.00", "-8").replace("C4 1", "D4 1");
        conflict(
            BASE,
            &draft,
            &BASE.replace("// keep", "// private text"),
            "track:a:gain",
        );
        conflict(BASE, &draft, &BASE.replace("C4 1", "F4 1"), "note:riff:one");
        conflict(
            BASE,
            &draft,
            &BASE.replace("lead 1:1", "lead 2:1"),
            "pattern:riff",
        );
        conflict(
            BASE,
            &draft,
            &BASE.replace("tempo 120", "tempo 110"),
            "project:tempo",
        );
    }

    #[test]
    fn a_source_edit_conflicts_with_new_users_but_not_an_unrelated_placement() {
        let note = BASE.replace("C4 1", "D4 1");
        let shared = BASE.replace("low 1:1 bass", "low 1:1 riff");
        conflict(BASE, &note, &shared, "pattern:riff");
        let moved = BASE.replace("low 1:1", "low 2:1");
        assert_eq!(
            merge(BASE, &note, &moved).unwrap(),
            moved.replace("C4 1", "D4 1")
        );
    }

    #[test]
    fn a_chord_member_is_a_dependency_even_when_it_has_no_separate_row() {
        let chord = BASE.replace("C4 1 id one", "C4+G4 1 id one");
        let expanded = chord.replace("C4+G4 1 id one", "C4 1 id one\r\n  note 1:1 A4 1 id one_c1");
        let other = chord.replace("E4 1", "F4 1");
        assert_eq!(
            merge(&chord, &expanded, &other).unwrap(),
            expanded.replace("E4 1", "F4 1")
        );
        let bound = chord.replace("finish", concat!(
            "curve_source shape 1\r\ncurve_point shape p 0 0 linear\r\n",
            "curve_instance touch shape note home:lead:one_c1 track:a:velocity expression 1 127\r\nfinish",
        ));
        conflict(&chord, &expanded, &bound, "note:riff:one_c1");
    }

    #[test]
    fn adjacent_comments_cannot_silently_change_object_identity() {
        let base = BASE.replace("  gain", "  // first group\r\n  gain");
        let deleted = base.replace("  gain\t-6.00// keep\r\n", "");
        let annotated = base.replace("  clip lead", "  // second group\r\n  clip lead");
        conflict(&base, &deleted, &annotated, "identities");
    }

    #[test]
    fn curve_points_follow_the_bound_source_note_and_parameter_fallback() {
        let source = BASE.replace("finish", concat!(
            "curve_source shape 1\r\ncurve_point shape p 0 0 linear\r\n",
            "curve_instance touch shape note home:lead:one track:a:velocity expression 1 127\r\n",
            "curve_instance volume shape 0 1 track:a:gain level -20 0\r\nfinish",
        ));
        let point = source.replace("shape p 0 0", "shape p 0 0.5");
        conflict(
            &source,
            &point,
            &source.replace("C4 1", "D4 1"),
            "note:riff:one",
        );
        conflict(
            &source,
            &point,
            &source.replace("-6.00", "-4"),
            "track:a:gain",
        );
        let other = source.replace("E4 1", "F4 1");
        assert_eq!(
            merge(&source, &point, &other).unwrap(),
            point.replace("E4 1", "F4 1")
        );
        let lane = source.replace("note home:lead:one", "0 4");
        conflict(
            &lane,
            &lane.replace("shape p 0 0", "shape p 0 0.5"),
            &lane.replace("E4 1", "F4 1"),
            "track:a:velocity",
        );
    }

    #[test]
    fn independent_tracks_can_have_a_shared_instrument_dependency() {
        let parts = BASE
            .replace("  gain", "  insert slot 0\r\n  send part_low slot:1 b -6\r\n  gain")
            .replace("finish", concat!(
                "instrument_part low rack b 2 2 \"Bass\"\r\n",
                "instrument_part main rack a 1 1 \"Keys\"\r\n",
                "plugin_device rack a slot vst3 0123456789ABCDEF0123456789ABCDEF - on\r\nfinish",
            ));
        conflict(
            &parts,
            &parts.replace("C4 1", "G4 1"),
            &parts.replace("C2 1", "D2 1"),
            "plugin:rack",
        );
    }

    #[test]
    fn combined_validation_reports_only_shared_objects() {
        let add = |uid: &str| {
            BASE.replace(
                "  clip low",
                &format!("  clip private_name 3:1 bass uid {uid}\r\n  clip low"),
            )
        };
        let (code, reason) = merge(BASE, &add("draft:hidden"), &add("b:shown")).unwrap_err();
        assert_eq!(code, "conflict");
        assert!(reason.contains("clip:b:shown"), "{reason}");
        assert!(
            !reason.contains("private_name") && !reason.contains("hidden"),
            "{reason}"
        );
    }

    #[test]
    fn one_sided_changes_need_no_replay_but_divergent_structure_is_guarded() {
        let added = BASE.replace("finish", "track bus \"Bus\"\r\nend\r\nfinish");
        assert_eq!(merge(BASE, &added, BASE).unwrap(), added);
        assert_eq!(merge(BASE, BASE, &added).unwrap(), added);
        assert_eq!(merge(BASE, &added, &added).unwrap(), added);
        conflict(BASE, &added, &BASE.replace("-6.00", "-2"), "structure");
        let mut stale = doc(BASE, 1);
        stale.error = Some("private text".into());
        let latest = doc(BASE, 2);
        let (code, reason) = rebase_draft(&stale, &latest, &latest).unwrap_err();
        assert_eq!(code, "conflict");
        assert!(!reason.contains("private text"));
    }
}
