//! Local Session View preferences. The current dock geometry is never saved here.
use serde::{Deserialize, Serialize};

/// The track axis of the matrix. Arrangement time always runs left to right.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Rows,
    Columns,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Placement {
    SideBySide,
    Stacked,
    #[default]
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Preferences {
    pub fixed: Option<Direction>,
    pub side_by_side: Direction,
    pub stacked: Direction,
    pub other: Direction,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            fixed: None,
            side_by_side: Direction::Rows,
            stacked: Direction::Columns,
            other: Direction::Columns,
        }
    }
}

impl Preferences {
    pub fn direction(self, placement: Placement) -> Direction {
        self.fixed.unwrap_or(match placement {
            Placement::SideBySide => self.side_by_side,
            Placement::Stacked => self.stacked,
            Placement::Other => self.other,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Direction::*, Placement::*, Preferences};
    use serde_json::json;

    #[test]
    fn session_view_overrides_and_pins_preserve_each_automatic_choice() {
        let directions = |p: Preferences| [SideBySide, Stacked, Other].map(|d| p.direction(d));
        let mut p = Preferences::default();
        assert_eq!(directions(p), [Rows, Columns, Columns]);
        p.other = Rows;
        assert_eq!(directions(p), [Rows, Columns, Rows]);
        p.side_by_side = Columns;
        p.stacked = Rows;
        for fixed in [Rows, Columns] {
            p.fixed = Some(fixed);
            assert_eq!(directions(p), [fixed; 3]);
            let saved = serde_json::to_value(p).unwrap();
            p = serde_json::from_value(saved).unwrap();
            assert_eq!(directions(p), [fixed; 3]);
            p.fixed = None;
            assert_eq!(directions(p), [Columns, Rows, Rows]);
        }
    }

    #[test]
    fn session_view_only_defaults_missing_preferences() {
        let p: Preferences = serde_json::from_value(json!({"stacked":"rows"})).unwrap();
        assert_eq!(p.side_by_side, Rows);
        assert_eq!(p.stacked, Rows);
        assert_eq!(p.other, Columns);
        assert_eq!(p.fixed, None);
        for invalid in [json!({"fixed":"auto"}), json!({"row":true})] {
            assert!(serde_json::from_value::<Preferences>(invalid).is_err());
        }
    }
}
