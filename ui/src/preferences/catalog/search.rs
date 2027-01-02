use super::{SETTINGS, group_name, page_name};
use crate::{actions, tr};
use std::{collections::HashMap, sync::LazyLock};

// The locale groups characters used in settings and action titles by their
// pinyin initial. Phrase aliases cover alternate readings and abbreviations.
fn initials(text: &str) -> String {
    static LETTERS: LazyLock<HashMap<char, char>> = LazyLock::new(|| {
        let mut letters = HashMap::new();
        for initial in 'a'..='z' {
            let chars = tr(true, &format!("search.initial.{initial}"));
            for c in chars.chars().filter(|c| !c.is_ascii()) {
                letters.insert(c, initial);
            }
        }
        letters
    });
    if text.is_ascii() {
        return String::new();
    }
    text.chars()
        .filter_map(|c| {
            if c.is_ascii_alphanumeric() {
                Some(c.to_ascii_lowercase())
            } else {
                LETTERS.get(&c).copied()
            }
        })
        .collect()
}

pub(super) static INDEX: LazyLock<Vec<Index>> = LazyLock::new(|| {
    SETTINGS
        .iter()
        .map(|s| Index::new(s.page, s.target, s.id, s.label, s.help))
        .collect()
});

pub(super) struct Index {
    names: [String; 2],
    aliases: String,
    path: String,
    other: String,
}

impl Index {
    pub(super) fn new(page: usize, target: &str, id: &str, label: &str, help: &str) -> Self {
        let group = group_name(page);
        let page = page_name(page);
        let key = format!("search.{id}");
        let mut aliases = tr(true, &key);
        if aliases == key {
            aliases.clear();
        }
        if id == "plugin_format_order" && velto_protocol::plugins::PluginFormat::Auv2.can_add() {
            aliases.push_str(" au auv2 auv3 audio unit");
        }
        let localized = tr(true, label);
        let path = [group, page, target]
            .map(|part| {
                let name = tr(true, part);
                format!("{part} {name} {}", initials(&name))
            })
            .join(" ");
        Self {
            aliases: format!("{aliases} {}", initials(&localized)).to_lowercase(),
            names: [label.to_lowercase(), localized.to_lowercase()],
            path: path.to_lowercase(),
            other: format!("{id} {help} {}", tr(true, help)).to_lowercase(),
        }
    }

    fn score(&self, term: &str) -> Option<usize> {
        if self.names.iter().any(|n| n == term) {
            Some(100)
        } else if self.names.iter().any(|n| n.contains(term)) {
            Some(80)
        } else if self.aliases.split_whitespace().any(|a| a == term) {
            Some(70)
        } else if self.aliases.contains(term) {
            Some(60)
        } else if self.path.contains(term) {
            Some(40)
        } else if self.other.contains(term) {
            Some(30)
        } else if term.len() >= 4
            && term.is_ascii()
            && self
                .names
                .iter()
                .chain([&self.aliases, &self.path])
                .flat_map(|s| s.split(|c: char| !c.is_ascii_alphanumeric()))
                .any(|word| close(word.as_bytes(), term.as_bytes()))
        {
            Some(10)
        } else if (term.is_ascii() && term.len() >= 5
            || !term.is_ascii() && term.chars().count() >= 3)
            && self.names.iter().any(|name| {
                let mut letters = name.chars();
                term.chars().all(|c| letters.any(|letter| letter == c))
            })
        {
            Some(5)
        } else {
            None
        }
    }
}

// Accept a missing, extra, replaced or transposed letter without allocating
// an edit-distance matrix on every keystroke. Both inputs are ASCII words.
fn close(word: &[u8], term: &[u8]) -> bool {
    if word.len().abs_diff(term.len()) > 1 {
        return false;
    }
    let common = word.iter().zip(term).take_while(|(a, b)| a == b).count();
    let (a, b) = (&word[common..], &term[common..]);
    match a.len().cmp(&b.len()) {
        std::cmp::Ordering::Greater => &a[1..] == b,
        std::cmp::Ordering::Less => a == &b[1..],
        std::cmp::Ordering::Equal => {
            a.is_empty()
                || a[1..] == b[1..]
                || (a.len() >= 2 && a[0] == b[1] && a[1] == b[0] && a[2..] == b[2..])
        }
    }
}

pub(super) struct Query {
    terms: Vec<String>,
    chord: Option<String>,
}

impl Query {
    pub(super) fn new(input: &str) -> Self {
        let input = input
            .to_lowercase()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .replace(" +", "+")
            .replace("+ ", "+");
        let chord = (input.contains('+') || input.split_whitespace().nth(1).is_some())
            .then(|| actions::normalize(&input).ok())
            .flatten();
        let mut terms: Vec<_> = input
            .split([' ', '/'])
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        if terms.is_empty() && !input.is_empty() {
            terms.push(input);
        }
        Self { terms, chord }
    }

    pub(super) fn exact_key(&self, key: &str) -> bool {
        self.chord.as_deref() == Some(key) || matches!(self.terms.as_slice(), [term] if term == key)
    }

    pub(super) fn score(&self, index: &Index, keys: &[&str]) -> Option<usize> {
        // An entire combination is a key lookup. A longer modifier name
        // starting with the same letter must not match the final key.
        if let Some(chord) = &self.chord {
            return keys.contains(&chord.as_str()).then_some(150);
        }
        self.terms
            .iter()
            .map(|term| {
                if keys.contains(&term.as_str()) {
                    Some(120)
                } else if keys.iter().any(|key| {
                    key.split_whitespace()
                        .any(|stroke| stroke == term || stroke.split('+').any(|part| part == term))
                }) {
                    Some(50)
                } else {
                    index.score(term)
                }
            })
            .sum()
    }
}
