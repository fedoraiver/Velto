use super::{Edit, Text, clips::uid_suffix, code, find_clip, find_track, new_id, replace_body};
use crate::{
    api::{NoteAction, NoteEdit},
    format,
    model::{BeatRange, Clip, Note, Project},
};
use std::collections::{BTreeMap, HashMap, HashSet};

impl Text<'_> {
    /// Keep steps, chords, IDs and comments while converting local bar
    /// positions to a different project numerator.
    pub(super) fn rebar(&self, block: &str, beats: u32) -> Result<String, String> {
        if beats == self.beats {
            return Ok(block.to_owned());
        }
        let (length, notes) = format::pattern_data(block, beats)?;
        let starts: HashMap<_, _> = notes
            .into_iter()
            .map(|(note, line)| (line, note.start))
            .collect();
        let mut result = String::new();
        for (index, line) in block.split_inclusive('\n').enumerate() {
            let mut fields = code(line).split_whitespace();
            match fields.next() {
                Some("pattern") => {
                    let id = fields.next().ok_or("Missing pattern ID.")?;
                    result.push_str(&replace_body(line, &format!("pattern {id} beats {length}")));
                }
                Some("note") => {
                    let start = starts.get(&(index + 1)).ok_or("Missing pattern note.")?;
                    let position = fields.next().ok_or("Missing note position.")?;
                    result.push_str(&line.replacen(position, &self.position(*start), 1));
                }
                _ => result.push_str(line),
            }
        }
        Ok(result)
    }

    fn pattern_header(&self, id: &str, length: f64) -> String {
        let beats = f64::from(self.beats);
        if length % beats == 0. && length / beats <= 4096. {
            format!("pattern {id} {}", length / beats)
        } else {
            format!("pattern {id} beats {length}")
        }
    }

    fn note_body(&self, n: &Note) -> String {
        format!(
            "note {} {} {} {} id {}",
            self.position(n.start),
            n.midi,
            n.length,
            n.velocity,
            n.id.rsplit(':').next().unwrap()
        )
    }

    pub(super) fn new_pattern<'a>(
        &mut self,
        length: f64,
        notes: impl Iterator<Item = &'a Note>,
    ) -> String {
        if self.patterns.is_empty() {
            for row in &self.lines {
                let mut words = code(row).split_whitespace();
                if words.next() == Some("pattern") {
                    self.patterns.insert(words.next().unwrap().into());
                }
            }
        }
        let id = new_id(
            "pattern",
            self.patterns
                .iter()
                .chain(self.reserved.into_iter().flatten())
                .map(String::as_str),
        );
        self.patterns.insert(id.clone());
        let nl = self.newline;
        let mut block = self.pattern_header(&id, length);
        block.push_str(nl);
        for note in notes {
            block.push_str(&format!("  {}{nl}", self.note_body(note)));
        }
        block.push_str(&format!("end{nl}"));
        let at = self
            .lines
            .iter()
            .rposition(|l| code(l) == "finish")
            .unwrap();
        self.insert(at, block);
        id
    }

    // Edits address the audible, expanded notes. Shared patterns and placements with
    // repeat/transpose options detach on the first edit. Subsequent edits reuse the copy.
    pub(super) fn revise_pattern(
        &mut self,
        project: &Project,
        clip: &Clip,
        length: f64,
        notes: &[Option<Note>],
        copy: bool,
    ) -> Result<String, String> {
        let options = code(self.lines[clip.line])
            .split_whitespace()
            .skip(4)
            .step_by(2)
            .any(|s| s == "repeat" || s == "transpose");
        let shared = project
            .tracks
            .iter()
            .flat_map(|t| t.all_clips())
            .any(|c| c.pattern_line == clip.pattern_line && c.line != clip.line);
        if copy || options || shared {
            return Ok(self.new_pattern(length, notes.iter().flatten()));
        }
        let header = clip.pattern_line;
        let end = self.end(header);
        let (_, rows) = format::pattern_data(&self.lines[header..=end].concat(), self.beats)?;
        self.write_pattern(
            clip,
            length,
            notes,
            end,
            rows.into_iter().map(|(_, row)| row),
        );
        Ok(clip.pattern.clone())
    }

    fn write_pattern(
        &mut self,
        clip: &Clip,
        length: f64,
        notes: &[Option<Note>],
        end: usize,
        rows: impl Iterator<Item = usize>,
    ) {
        let header = clip.pattern_line;
        let resize = length != clip.length;
        if resize {
            self.replace(header, &self.pattern_header(&clip.pattern, length));
        }
        // A chord or step can contribute multiple notes in non-contiguous sorted positions.
        // Expand only lines that actually changed, retaining their indentation and comments.
        let mut groups = BTreeMap::<usize, Vec<usize>>::new();
        for (i, row) in rows.enumerate() {
            groups.entry(header + row - 1).or_default().push(i);
        }
        // An implicit ID is numbered among earlier implicit notes of the same
        // pitch and time. Materialize the later siblings only if that count changes.
        let mut materialized = HashSet::new();
        let key = |i: usize| (clip.notes[i].midi, clip.notes[i].start.to_bits());
        for (line, group) in groups {
            let row = self.lines[line];
            let rescale_step = resize && code(row).split_whitespace().next() == Some("step");
            let implicit = code(row).split_whitespace().rev().nth(1) != Some("id");
            if !rescale_step
                && group.iter().all(|&i| {
                    notes[i].as_ref() == Some(&clip.notes[i])
                        && (!implicit || !materialized.contains(&key(i)))
                })
            {
                continue;
            }
            if implicit {
                materialized.extend(group.iter().copied().map(key));
            }
            let indent = &row[..row.len() - row.trim_start().len()];
            let body = group
                .into_iter()
                .filter_map(|i| notes[i].as_ref())
                .map(|n| self.note_body(n))
                .collect::<Vec<_>>()
                .join(&format!("{}{indent}", self.newline));
            self.replace(line, &body);
        }
        for n in notes[clip.notes.len()..].iter().flatten() {
            self.insert(end, format!("  {}{}", self.note_body(n), self.newline));
        }
    }
}

struct NoteSet<'a> {
    slots: Vec<Option<Note>>,
    by_id: HashMap<&'a str, usize>,
    next_id: usize,
    displayed: &'a Clip,
    length: f64,
}

impl<'a> NoteSet<'a> {
    fn new(target: &'a Clip, displayed: &'a Clip) -> Self {
        let mut by_id: HashMap<_, _> = target
            .notes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id.as_str(), i))
            .collect();
        if !std::ptr::eq(target, displayed) {
            for note in &displayed.notes {
                by_id.insert(&note.id, by_id[note.source_id.as_str()]);
            }
        }
        Self {
            slots: target.notes.iter().cloned().map(Some).collect(),
            by_id,
            next_id: target.notes.len(),
            displayed,
            length: target.length,
        }
    }

    fn selection(&self, e: &NoteEdit) -> Result<Vec<usize>, String> {
        let by_id = |id: &str| {
            self.by_id
                .get(id)
                .copied()
                .ok_or_else(|| "Unknown note ID in this clip.".to_owned())
        };
        let by_index = |index: usize| {
            by_id(
                &self
                    .displayed
                    .notes
                    .get(index)
                    .ok_or("Unknown note index.")?
                    .id,
            )
        };
        let indices = match (&e.note_id, &e.note_ids, e.index, &e.indices) {
            (None, None, None, None) if e.action == NoteAction::Add => return Ok(vec![]),
            _ if e.action == NoteAction::Add => return Err("Omit selectors for add.".into()),
            (None, None, None, None) if e.action == NoteAction::Quantize => {
                return Ok((0..self.slots.len()).collect());
            }
            (Some(id), None, None, None) => vec![by_id(id)?],
            (None, Some(ids), None, None) if !ids.is_empty() => ids
                .iter()
                .map(|s| by_id(s))
                .collect::<Result<Vec<_>, _>>()?,
            (None, None, Some(i), None) => vec![by_index(i)?],
            (None, None, None, Some(is)) if !is.is_empty() => is
                .iter()
                .copied()
                .map(by_index)
                .collect::<Result<Vec<_>, _>>()?,
            _ => return Err("Specify one of note_id, note_ids, index or indices.".into()),
        };
        let mut seen = HashSet::new();
        if indices
            .iter()
            .any(|&i| self.slots[i].is_none() || !seen.insert(i))
        {
            return Err("Each selected note must exist and appear only once.".into());
        }
        Ok(indices)
    }

    fn append(&mut self, mut note: Note, revision: u64) {
        // A preceding stage may already have used this revision and slot count.
        // Check aliases too, including the first placement in pattern scope.
        loop {
            note.id = format!("u{revision:x}_{}", self.next_id);
            self.next_id += 1;
            let displayed = format!("{}:{}", self.displayed.uid, note.id);
            if !self.by_id.contains_key(displayed.as_str()) {
                break;
            }
        }
        note.source_id.clear();
        self.slots.push(Some(note));
    }

    // Work backwards so each cut shortens the original occurrence and only
    // the new right-hand pieces need IDs. Never select a newly appended slot.
    fn split(&mut self, i: usize, e: &NoteEdit) -> Result<(), String> {
        let note = self.slots[i].as_ref().unwrap();
        let start = note.start;
        let original_end = start + note.length;
        let mut end = original_end;
        let origin = self.displayed.start;
        let mut cut = |at: f64| -> Result<(), String> {
            if at <= start
                || at >= end
                || BeatRange::same_beat(origin + at, origin + start)
                || BeatRange::same_beat(origin + at, origin + end)
            {
                return Ok(());
            }
            if self.slots.len() >= format::MAX_NOTES {
                return Err("Splitting would exceed the project note limit.".into());
            }
            let left = self.slots[i].as_mut().unwrap();
            let mut right = left.clone();
            left.length = at - start;
            right.start = at;
            right.length = end - at;
            self.append(right, e.revision);
            end = at;
            Ok(())
        };
        match (e.range, e.grid) {
            (Some(range), None) => {
                cut(range.end - origin)?;
                cut(range.start - origin)?;
            }
            (None, Some(grid)) if grid.is_finite() && grid > 0. => {
                // Bound the loop before converting tick numbers to integers.
                // Derive positions from ticks to avoid accumulated rounding.
                let first = (start / grid).floor();
                let last = (original_end / grid).ceil();
                if !last.is_finite()
                    || last - first > (format::MAX_NOTES + 1) as f64
                    || BeatRange::same_beat(origin + start, origin + start + grid)
                {
                    return Err("Grid is too fine to split these notes.".into());
                }
                for tick in (first as u64 + 1..last as u64).rev() {
                    cut(tick as f64 * grid)?;
                }
            }
            _ => return Err("Split requires either a range or a positive grid in beats.".into()),
        }
        Ok(())
    }

    fn apply(&mut self, e: &NoteEdit) -> Result<(), String> {
        use NoteAction::*;
        let indices = self.selection(e)?;
        let changed =
            e.start.is_some() || e.length.is_some() || e.velocity.is_some() || e.midi.is_some();
        if matches!(e.action, Delete | Quantize) && changed {
            return Err("Do not supply note properties for delete or quantize.".into());
        }
        if !matches!(e.action, Quantize | Split) && e.grid.is_some() {
            return Err("Only quantize and split accept a grid.".into());
        }
        if e.action != Split && e.range.is_some() {
            return Err("Only split accepts a range.".into());
        }
        match e.action {
            Add => self.append(
                Note {
                    start: e.start.ok_or("Add requires a start beat.")?,
                    midi: e.midi.ok_or("Add requires a MIDI pitch.")?,
                    velocity: e.velocity.unwrap_or(96),
                    length: e.length.unwrap_or(1.),
                    ..Default::default()
                },
                e.revision,
            ),
            Delete => {
                for i in indices {
                    self.slots[i] = None;
                }
            }
            Split => {
                if changed || e.scope.as_deref() == Some("pattern") {
                    return Err("Split requires instance scope and no note properties.".into());
                }
                for i in indices {
                    self.split(i, e)?;
                }
            }
            Quantize => {
                let grid = e
                    .grid
                    .filter(|g| g.is_finite() && *g > 0.)
                    .ok_or("Specify a positive grid in beats.")?;
                for i in indices {
                    let n = self.slots[i].as_mut().unwrap();
                    let last = ((self.length - n.length) / grid).floor();
                    n.start = (n.start / grid).round().min(last) * grid;
                }
            }
            Update | Duplicate => {
                if e.action == Update && !changed {
                    return Err("Specify at least one note property.".into());
                }
                let anchor = self.slots[indices[0]].as_ref().unwrap().clone();
                let default_shift = if e.action == Duplicate {
                    let (mut first, mut last) = (self.length, 0_f64);
                    for &i in &indices {
                        let n = self.slots[i].as_ref().unwrap();
                        first = first.min(n.start);
                        last = last.max(n.start + n.length);
                    }
                    last - first
                } else {
                    0.
                };
                let pitch = i16::from(e.midi.unwrap_or(anchor.midi)) - i16::from(anchor.midi);
                let velocity =
                    i16::from(e.velocity.unwrap_or(anchor.velocity)) - i16::from(anchor.velocity);
                for i in indices {
                    let mut n = self.slots[i].as_ref().unwrap().clone();
                    n.start = e
                        .start
                        .map_or(n.start + default_shift, |v| v + (n.start - anchor.start));
                    if let Some(v) = e.length {
                        n.length = v + (n.length - anchor.length);
                    }
                    n.midi = u8::try_from(i16::from(n.midi) + pitch)
                        .map_err(|_| "Pitch is outside the MIDI range.")?;
                    n.velocity = u8::try_from(i16::from(n.velocity) + velocity)
                        .map_err(|_| "Velocity is outside the MIDI range.")?;
                    validate(&n, self.length)?;
                    if e.action == Duplicate {
                        self.append(n, e.revision);
                    } else {
                        self.slots[i] = Some(n);
                    }
                }
            }
        }
        Ok(())
    }
}

fn validate(n: &Note, length: f64) -> Result<(), String> {
    if !(0.0..length).contains(&n.start) || n.length <= 0. || n.start + n.length > length + 1e-10 {
        return Err("Notes must have positive length and fit inside the target.".into());
    }
    if n.midi > 127 || !(1..=127).contains(&n.velocity) {
        return Err("Pitch must be 0 to 127 and velocity must be 1 to 127.".into());
    }
    Ok(())
}

/// Consecutive ID-addressed changes on a clip use a single index and source pass.
pub fn note_batch(
    project: &Project,
    source: &str,
    edits: &[NoteEdit],
    reserved: &HashSet<String>,
) -> Result<Edit, String> {
    let first = edits.first().ok_or("No note edits.")?;
    let track = find_track(project, &first.track)?;
    let clip = find_clip(track, &first.clip)?;
    if clip.media.is_some() {
        return Err("Choose a MIDI clip to edit notes.".into());
    }
    let mut text = Text::new(source, project);
    text.reserved = Some(reserved);
    let pattern;
    let mut pattern_rows = None;
    let target = match first.scope.as_deref().unwrap_or("instance") {
        "instance" => clip,
        "pattern" => {
            let end = text.end(clip.pattern_line);
            let block = text.lines[clip.pattern_line..=end].concat();
            let (length, rows) = format::pattern_data(&block, text.beats)?;
            // Keep the stable sort's source rows for writing this same block.
            let (notes, rows): (Vec<_>, Vec<_>) = rows
                .into_iter()
                .map(|(mut n, row)| {
                    n.id = format!("{}:{}", clip.pattern, n.id);
                    n.source_id = n.id.clone();
                    (n, row)
                })
                .unzip();
            pattern_rows = Some((end, rows));
            pattern = Clip {
                length,
                notes,
                pattern: clip.pattern.clone(),
                pattern_line: clip.pattern_line,
                id: clip.id.clone(),
                uid: clip.uid.clone(),
                start: clip.start,
                line: clip.line,
                media: None,
            };
            &pattern
        }
        _ => return Err("Scope must be instance or pattern.".into()),
    };
    let mut batch = NoteSet::new(target, clip);
    for e in edits {
        if (e.track.as_str(), e.clip.as_str(), &e.scope)
            != (first.track.as_str(), first.clip.as_str(), &first.scope)
        {
            return Err("A note batch must have one target and scope.".into());
        }
        if e.range.is_some_and(|r| !r.within(project.beats())) {
            return Err("Specify a nonempty range inside the project in beats.".into());
        }
        batch.apply(e)?;
    }
    let notes = batch.slots;
    let changed = notes.len() != target.notes.len()
        || notes
            .iter()
            .zip(&target.notes)
            .any(|(n, old)| n.as_ref() != Some(old));
    if changed {
        for n in notes.iter().flatten() {
            validate(n, target.length)?;
        }
        if let Some((end, rows)) = pattern_rows {
            text.write_pattern(target, target.length, &notes, end, rows.into_iter());
        } else {
            let pattern = text.revise_pattern(project, clip, target.length, &notes, false)?;
            if pattern != clip.pattern {
                text.replace(
                    clip.line,
                    &format!(
                        "clip {} {} {pattern}{}",
                        clip.id,
                        super::project_position(project, clip.start),
                        uid_suffix(clip, track, &clip.id)
                    ),
                );
            }
        }
    }
    Ok(text.finish(Some((track.id.clone(), Some(clip.id.clone())))))
}
