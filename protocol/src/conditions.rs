//! Shared conditions for command availability and user key bindings.
use serde_json::Value;
use std::sync::LazyLock;

mod overlap;
pub(crate) use overlap::KeyboardCondition;

/// True only if the desktop can prove the two binding predicates cannot coincide.
pub fn keyboard_disjoint(a: &str, b: &str) -> bool {
    KeyboardCondition::parse(a).disjoint(&KeyboardCondition::parse(b))
}

pub const KEYS: &[&str] = &[
    "windowFocus",
    "panel",
    "window",
    "mouseTarget",
    "textInputFocus",
    "terminalFocus",
    "pianoRollFocus",
    "arrangementFocus",
    "notesSelected",
    "clipSelected",
    "trackSelected",
    "playing",
    "hasProject",
    "tool",
    "grid",
    "snap_mode",
    "snap",
    "snap_bypassed",
];

/// Parse every branch, including branches whose value cannot affect the result.
/// Unknown keys and malformed expressions must never turn into truth via negation.
pub fn evaluate(rule: &str, context: &Value) -> Result<bool, String> {
    parse(rule, context)
}

fn parse<'a, E: Expression<'a>>(rule: &'a str, context: &Value) -> Result<E, String> {
    if rule.len() > 4096 {
        return Err("A condition can contain at most 4096 bytes.".into());
    }
    if rule.trim().is_empty() {
        return Ok(E::constant(true));
    }
    let mut parser = Parser {
        source: rule,
        rest: rule,
        context,
    };
    let result = parser.or(0)?;
    if !parser.rest.trim().is_empty() {
        return Err(parser.error("Unexpected token"));
    }
    Ok(result)
}

pub fn validate(rule: &str) -> Result<(), String> {
    evaluate(rule, &VALIDATION_CONTEXT).map(|_| ())
}

static VALIDATION_CONTEXT: LazyLock<Value> = LazyLock::new(|| {
    let mut context = serde_json::json!({});
    for &key in KEYS {
        context[key] = match key {
            "panel" | "window" | "tool" | "snap_mode" | "mouseTarget" => {
                Value::String(String::new())
            }
            "grid" => Value::from(0.),
            _ => Value::Bool(false),
        };
    }
    context
});

#[derive(Clone, Copy, PartialEq)]
enum Literal<'a> {
    Bool(bool),
    Text(&'a str),
    Number(f64),
}

// Dispatch evaluates directly, while previews use the same grammar and typed
// comparisons to reason about all possible contexts.
trait Expression<'a>: Sized {
    fn constant(value: bool) -> Self;
    fn equals(key: &'a str, actual: &Value, expected: Literal<'a>) -> Self;
    fn negate(self) -> Self;
    fn and(self, other: Self) -> Self;
    fn or(self, other: Self) -> Self;
}

impl<'a> Expression<'a> for bool {
    fn constant(value: bool) -> Self {
        value
    }

    fn equals(_: &'a str, actual: &Value, expected: Literal<'a>) -> Self {
        match expected {
            Literal::Bool(b) => actual.as_bool() == Some(b),
            Literal::Text(s) => actual.as_str() == Some(s),
            Literal::Number(n) => actual.as_f64() == Some(n),
        }
    }

    fn negate(self) -> Self {
        !self
    }

    fn and(self, other: Self) -> Self {
        self && other
    }

    fn or(self, other: Self) -> Self {
        self || other
    }
}

struct Parser<'a, 'c> {
    source: &'a str,
    rest: &'a str,
    context: &'c Value,
}

impl<'a> Parser<'a, '_> {
    fn error(&self, message: &str) -> String {
        format!(
            "{message} at byte {}",
            self.source.len() - self.rest.trim_start().len()
        )
    }

    fn take(&mut self, token: &str) -> bool {
        self.rest = self.rest.trim_start();
        if let Some(rem) = self.rest.strip_prefix(token) {
            self.rest = rem;
            true
        } else {
            false
        }
    }

    fn word(&mut self) -> Result<&'a str, String> {
        self.rest = self.rest.trim_start();
        let len = self
            .rest
            .bytes()
            .take_while(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'_' | b':' | b'.' | b'-'))
            .count();
        if len == 0 {
            return Err(self.error("Expected a name or literal"));
        }
        let (word, rem) = self.rest.split_at(len);
        self.rest = rem;
        Ok(word)
    }

    fn or<E: Expression<'a>>(&mut self, depth: u8) -> Result<E, String> {
        let mut value = self.and::<E>(depth)?;
        while self.take("||") {
            value = value.or(self.and(depth)?);
        }
        Ok(value)
    }

    fn and<E: Expression<'a>>(&mut self, depth: u8) -> Result<E, String> {
        let mut value = self.unary::<E>(depth)?;
        while self.take("&&") {
            value = value.and(self.unary(depth)?);
        }
        Ok(value)
    }

    fn unary<E: Expression<'a>>(&mut self, depth: u8) -> Result<E, String> {
        if depth >= 48 {
            return Err(self.error("Condition is nested too deeply"));
        }
        if self.take("!") {
            return Ok(self.unary::<E>(depth + 1)?.negate());
        }
        if self.take("(") {
            let result = self.or(depth + 1)?;
            if !self.take(")") {
                return Err(self.error("Expected ')'"));
            }
            return Ok(result);
        }
        let key = self.word()?;
        match key {
            "true" => return Ok(E::constant(true)),
            "false" => return Ok(E::constant(false)),
            _ if !KEYS.contains(&key) => return Err(format!("Unknown context key '{key}'")),
            _ => (),
        }
        let actual = self
            .context
            .get(key)
            .ok_or_else(|| format!("Missing context key '{key}'"))?;
        let valid = match key {
            "panel" | "window" | "tool" | "snap_mode" | "mouseTarget" => actual.is_string(),
            "grid" => actual.is_number(),
            _ => actual.is_boolean(),
        };
        if !valid {
            return Err(format!("Invalid value for context key '{key}'"));
        }
        let equal = if self.take("==") {
            true
        } else if self.take("!=") {
            false
        } else {
            if !actual.is_boolean() {
                return Err(format!("'{key}' requires a comparison"));
            }
            return Ok(E::equals(key, actual, Literal::Bool(true)));
        };
        let literal = if self.take("'") || self.take("\"") {
            let quote = self.source.as_bytes()[self.source.len() - self.rest.len() - 1] as char;
            let (value, rem) = self
                .rest
                .split_once(quote)
                .ok_or_else(|| self.error("Unclosed string"))?;
            self.rest = rem;
            if !actual.is_string() {
                return Err(format!("A string cannot be compared with '{key}'"));
            }
            value
        } else {
            self.word()?
        };
        let expected = match actual {
            Value::String(_) => Literal::Text(literal),
            Value::Bool(_) => Literal::Bool(
                literal
                    .parse::<bool>()
                    .map_err(|_| self.error("Expected true or false"))?,
            ),
            Value::Number(_) => Literal::Number(
                literal
                    .parse::<f64>()
                    .ok()
                    .filter(|n| n.is_finite())
                    .ok_or_else(|| self.error("Expected a finite number"))?,
            ),
            _ => return Err(format!("Invalid value for context key '{key}'")),
        };
        let matches = E::equals(key, actual, expected);
        Ok(if equal { matches } else { matches.negate() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn unknown_keys_never_activate_a_binding() {
        for rule in [
            "!terminalFoucs",
            "true || terminalFoucs",
            "false && !typo",
            "!terminalFocus && (",
            "windowFocus != typo",
            "grid == NaN",
            "panel == 'x",
            "windowFocus &&",
            "panel === piano",
        ] {
            assert!(validate(rule).is_err(), "{rule}");
        }
        assert!(evaluate("!windowFocus", &json!({})).is_err());
        assert!(evaluate("windowFocus != false", &json!({"windowFocus":"true"})).is_err());
        assert!(validate(&"!".repeat(65)).is_err());
    }

    #[test]
    fn boolean_precedence_and_typed_comparisons() {
        let c = json!({"playing":false,"tool":"draw","grid":0.25,"window":"detached:piano","notesSelected":true});
        for rule in [
            "playing || notesSelected && !playing",
            "(notesSelected && grid == 0.25) && tool != erase",
            "!playing && window == 'detached:piano'",
            "tool == \"draw\" && playing == false",
        ] {
            assert_eq!(evaluate(rule, &c), Ok(true), "{rule}");
        }
        assert_eq!(
            evaluate("!(playing || notesSelected) || grid != 0.25", &c),
            Ok(false)
        );
    }
}
