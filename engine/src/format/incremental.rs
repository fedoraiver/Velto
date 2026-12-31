use super::{HashMap, Index, MAX_NOTES, Parsed, Pattern, Project, Reader, parse_detailed, pattern};
use std::sync::Arc;

#[cfg(test)]
mod tests;

/// Retain only the pattern definitions of the last successful parse. Neither
/// project identity nor a revision number is sufficient to identify draft text.
#[derive(Default)]
pub(crate) struct ParseCache {
    definitions: HashMap<String, Definition>,
}

impl ParseCache {
    pub(crate) fn parse_document(
        &mut self,
        source: &str,
        temporary_id: &str,
    ) -> Parsed<(Project, Index)> {
        parse_detailed(source, temporary_id, Some(self))
            .map_err(|(line, message)| format!("Line {line}: {message}"))
    }
}

struct Block {
    beats: u32,
    header: Box<str>,
    body: Box<str>,
    lines: usize,
    pattern: Pattern,
}

enum Data {
    Once(Pattern),
    Reusable(Arc<Block>),
}

pub(super) struct Definition {
    pub(super) line: usize,
    pub(super) checked_repeats: usize,
    data: Data,
}

impl Definition {
    pub(super) fn pattern(&self) -> &Pattern {
        match &self.data {
            Data::Once(pattern) => pattern,
            Data::Reusable(block) => &block.pattern,
        }
    }

    fn reuse(&self, r: &mut Reader, beats: u32, count: &mut usize) -> Option<Self> {
        let Data::Reusable(block) = &self.data else {
            return None;
        };
        // A changed prefix can put a formerly valid block over the project
        // budget. Let the parser report the first offending note or step line.
        if block.beats != beats
            || block.header.as_ref() != r.rest
            || *count + block.pattern.notes.len() > MAX_NOTES
        {
            return None;
        }
        // A valid document always has a newline after the pattern's end
        // (at least the finish command follows it). Match that boundary too.
        let tail = r.remaining.strip_prefix(block.body.as_ref())?;
        let line = r.at;
        r.remaining = tail;
        r.at += block.lines;
        r.rest = "";
        *count += block.pattern.notes.len();
        Some(Self {
            line,
            checked_repeats: self.checked_repeats,
            data: Data::Reusable(Arc::clone(block)),
        })
    }
}

pub(super) struct Patterns<'a> {
    previous: Option<&'a mut ParseCache>,
    current: HashMap<String, Definition>,
}

impl<'a> Patterns<'a> {
    pub(super) fn new(previous: Option<&'a mut ParseCache>) -> Self {
        Self {
            previous,
            current: HashMap::new(),
        }
    }

    pub(super) fn read(&mut self, r: &mut Reader, beats: u32, count: &mut usize) -> Parsed<()> {
        let id = r.id()?;
        if self.current.contains_key(&id) {
            return Err(format!("Duplicate pattern ID '{id}'."));
        }
        if let Some(previous) = &self.previous
            && let Some(old) = previous.definitions.get(&id)
            && let Some(reused) = old.reuse(r, beats, count)
        {
            self.current.insert(id, reused);
            return Ok(());
        }

        let (line, header, body) = (r.at, r.rest, r.remaining);
        let pattern = pattern(r, beats, count)?;
        let data = if self.previous.is_some() {
            Data::Reusable(Arc::new(Block {
                beats,
                header: header.into(),
                body: body[..body.len() - r.remaining.len()].into(),
                lines: r.at - line,
                pattern,
            }))
        } else {
            Data::Once(pattern)
        };
        self.current.insert(
            id,
            Definition {
                line,
                checked_repeats: 0,
                data,
            },
        );
        Ok(())
    }

    pub(super) fn get_mut(&mut self, id: &str) -> Option<&mut Definition> {
        self.current.get_mut(id)
    }

    pub(super) fn commit(self) {
        if let Some(previous) = self.previous {
            previous.definitions = self.current;
        }
    }
}
