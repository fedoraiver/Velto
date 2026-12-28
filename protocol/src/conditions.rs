//! Shared conditions for command availability and user key bindings.
use serde_json::Value;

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
    if rule.len() > 4096 {
        return Err("A condition can contain at most 4096 bytes.".into());
    }
    if rule.trim().is_empty() {
        return Ok(true);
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
    evaluate(rule, &context).map(|_| ())
}

struct Parser<'a> {
    source: &'a str,
    rest: &'a str,
    context: &'a Value,
}

impl<'a> Parser<'a> {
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

    fn or(&mut self, depth: u8) -> Result<bool, String> {
        let mut value = self.and(depth)?;
        while self.take("||") {
            value |= self.and(depth)?;
        }
        Ok(value)
    }

    fn and(&mut self, depth: u8) -> Result<bool, String> {
        let mut value = self.unary(depth)?;
        while self.take("&&") {
            value &= self.unary(depth)?;
        }
        Ok(value)
    }

    fn unary(&mut self, depth: u8) -> Result<bool, String> {
        if depth >= 48 {
            return Err(self.error("Condition is nested too deeply"));
        }
        if self.take("!") {
            return Ok(!self.unary(depth + 1)?);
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
            "true" => return Ok(true),
            "false" => return Ok(false),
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
            return actual
                .as_bool()
                .ok_or_else(|| format!("'{key}' requires a comparison"));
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
        let matches = match actual {
            Value::String(s) => s == literal,
            Value::Bool(b) => {
                *b == literal
                    .parse::<bool>()
                    .map_err(|_| self.error("Expected true or false"))?
            }
            Value::Number(n) => {
                let rhs = literal
                    .parse::<f64>()
                    .ok()
                    .filter(|n| n.is_finite())
                    .ok_or_else(|| self.error("Expected a finite number"))?;
                n.as_f64() == Some(rhs)
            }
            _ => return Err(format!("Invalid value for context key '{key}'")),
        };
        Ok(matches == equal)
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
