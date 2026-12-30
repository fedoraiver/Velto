//! Prove two keyboard conditions disjoint only if every pair of alternatives
//! contains contradictory requirements. Other context keys remain independent.
use super::{Expression, Literal, VALIDATION_CONTEXT, Value, parse};

#[derive(Clone, Copy)]
struct Requirement<'a> {
    key: &'a str,
    value: Literal<'a>,
    equal: bool,
}

impl Requirement<'_> {
    fn contradicts(&self, other: &Self) -> bool {
        self.key == other.key
            && if self.value == other.value {
                self.equal != other.equal
            } else {
                self.equal && other.equal
            }
    }
}

type Branch<'a> = Vec<Requirement<'a>>;

fn compatible(left: &Branch<'_>, right: &Branch<'_>) -> bool {
    !left.iter().any(|a| right.iter().any(|b| a.contradicts(b)))
}

// A conjunction of disjunctions can grow exponentially. Cap both dimensions
// of the expansion. None means unknown, whereas Some([]) means impossible.
const MAX_BRANCHES: usize = 32;
const MAX_REQUIREMENTS: usize = 32;
type Alternatives<'a> = Option<Vec<Branch<'a>>>;

fn union<'a>(left: Alternatives<'a>, right: Alternatives<'a>) -> Alternatives<'a> {
    let (mut left, right) = (left?, right?);
    if left.len() + right.len() > MAX_BRANCHES {
        return None;
    }
    left.extend(right);
    Some(left)
}

fn product<'a>(left: Alternatives<'a>, right: Alternatives<'a>) -> Alternatives<'a> {
    let (left, right) = (left?, right?);
    if left.len() * right.len() > MAX_BRANCHES {
        return None;
    }
    let mut result = Vec::new();
    for a in &left {
        for b in &right {
            if a.len() + b.len() > MAX_REQUIREMENTS {
                return None;
            }
            if compatible(a, b) {
                result.push(a.iter().chain(b).copied().collect());
            }
        }
    }
    Some(result)
}

// Keep the alternatives for both outcomes so negation can simply swap them.
struct Outcomes<'a> {
    yes: Alternatives<'a>,
    no: Alternatives<'a>,
}

impl<'a> Expression<'a> for Outcomes<'a> {
    fn constant(value: bool) -> Self {
        let always = Self {
            yes: Some(vec![vec![]]),
            no: Some(vec![]),
        };
        if value { always } else { always.negate() }
    }

    fn equals(key: &'a str, _: &Value, expected: Literal<'a>) -> Self {
        // ui/src/actions.rs derives both flags from the single focused panel.
        // Normalize booleans to equality or inequality with true.
        let (key, value, equal) = match (key, expected) {
            ("pianoRollFocus", Literal::Bool(b)) => ("panel", Literal::Text("piano"), b),
            ("arrangementFocus", Literal::Bool(b)) => ("panel", Literal::Text("arrangement"), b),
            (_, Literal::Bool(b)) => (key, Literal::Bool(true), b),
            _ => (key, expected, true),
        };
        let test = Requirement { key, value, equal };
        Self {
            yes: Some(vec![vec![test]]),
            no: Some(vec![vec![Requirement {
                equal: !equal,
                ..test
            }]]),
        }
    }

    fn negate(self) -> Self {
        Self {
            yes: self.no,
            no: self.yes,
        }
    }

    fn and(self, other: Self) -> Self {
        Self {
            yes: product(self.yes, other.yes),
            no: union(self.no, other.no),
        }
    }

    fn or(self, other: Self) -> Self {
        Self {
            yes: union(self.yes, other.yes),
            no: product(self.no, other.no),
        }
    }
}

pub(crate) struct KeyboardCondition<'a>(Alternatives<'a>);

impl<'a> KeyboardCondition<'a> {
    pub(crate) fn parse(rule: &'a str) -> Self {
        Self(
            parse::<Outcomes>(rule, &VALIDATION_CONTEXT)
                .ok()
                .and_then(|o| o.yes),
        )
    }

    pub(crate) fn disjoint(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => !a.iter().any(|x| b.iter().any(|y| compatible(x, y))),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disjoint_requires_a_contradiction_in_every_branch() {
        for (left, right, disjoint) in [
            ("playing", "!playing", true),
            ("!playing", "playing != false", true),
            (
                "!(playing || notesSelected)",
                "playing || notesSelected",
                true,
            ),
            (
                "!playing || notesSelected",
                "playing && notesSelected",
                false,
            ),
            ("!(playing && notesSelected)", "playing", false),
            ("pianoRollFocus == false", "panel == 'piano'", true),
            ("panel != arrangement", "arrangementFocus != false", true),
            (
                "arrangementFocus || pianoRollFocus",
                "panel == curves",
                true,
            ),
            ("pianoRollFocus || clipSelected", "arrangementFocus", false),
            (
                "!pianoRollFocus && !arrangementFocus",
                "panel == custom",
                false,
            ),
            ("panel != piano", "panel != arrangement", false),
            ("panel == \"piano\"", "pianoRollFocus", false),
            ("window == 'custom && !playing'", "playing", false),
            ("grid == 0.25", "grid == 2.5e-1", false),
            ("grid != 0.25", "grid == 2.5e-1", true),
            ("", "notesSelected && !notesSelected", true),
            ("true", "", false),
            ("false", "", true),
            ("false && unknown", "true", false),
            ("!playing && (", "playing", false),
        ] {
            let a = KeyboardCondition::parse(left);
            let b = KeyboardCondition::parse(right);
            assert_eq!(a.disjoint(&b), disjoint, "{left} vs {right}");
            assert_eq!(b.disjoint(&a), disjoint, "{right} vs {left}");
        }
    }

    #[test]
    fn expansion_limits_keep_uncertain_pairs_visible_even_under_negation() {
        let wide = vec!["playing"; MAX_BRANCHES + 1].join(" || ");
        let long = vec!["playing"; MAX_REQUIREMENTS + 1].join(" && ");
        for rule in [wide, long] {
            assert!(super::super::validate(&rule).is_ok());
            assert!(
                !KeyboardCondition::parse(&rule).disjoint(&KeyboardCondition::parse("!playing"))
            );
            assert!(
                !KeyboardCondition::parse(&format!("!({rule})"))
                    .disjoint(&KeyboardCondition::parse("playing"))
            );
        }
    }
}
