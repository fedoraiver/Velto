//! Each request owns a complete snapshot. No paths, session project, or
//! retained buffers are available here, even to a connected desktop.
use super::{Outcome, Value, format, invalid, json};
use crate::model::source::{self, Method};

pub(super) fn request(
    method: Method,
    text: Option<&str>,
    version: Option<u64>,
    offset: Option<usize>,
) -> Outcome<Value> {
    if method == Method::Initialize {
        if text.is_some() || version.is_some() || offset.is_some() {
            return Err(invalid("initialize takes no snapshot or offset."));
        }
        return Ok(json!({
            "protocol":1, "sync":"full", "offset_encoding":"utf-8", "line_base":1,
            "max_bytes":source::MAX_BYTES, "max_line_bytes":source::MAX_LINE,
            "methods":["initialize","open","change","diagnostics","completion","hover"]
        }));
    }
    let text = text.ok_or_else(|| invalid("Provide the full source snapshot."))?;
    let version = version.ok_or_else(|| invalid("Provide the draft version."))?;
    if text.len() > source::MAX_BYTES {
        return Err(invalid("Project file exceeds 4 MiB."));
    }
    if matches!(method, Method::Completion | Method::Hover) {
        let offset = offset
            .filter(|pos| text.is_char_boundary(*pos))
            .ok_or_else(|| invalid("Expected a UTF-8 byte offset within the draft."))?;
        return Ok(if method == Method::Completion {
            json!({"version":version, "items":source::complete(text, offset)})
        } else {
            json!({"version":version, "hover":source::hover(text, offset)})
        });
    }
    if offset.is_some() {
        return Err(invalid("Only completion and hover accept an offset."));
    }
    let diagnostics: Vec<_> = format::diagnostic(text).into_iter().collect();
    Ok(json!({"version":version,"diagnostics":diagnostics}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{self, Command};

    const DRAFT: &str = "\u{feff}velto 1\r\ntitle \"🎹 // Study\"//keep\r\ntempo 120\r\nmeter 4/4\r\nbars 2\r\nmedia m \"not-opened.wav\"\r\ntrack keys \"Keys\"\r\n  clip c 1:1 motif\r\nend\r\npattern motif 1\r\n  note 1:1 F#3 1\r\nend\r\nfinish\r\n";

    #[test]
    fn source_language_catalog_and_full_snapshot_lifecycle() {
        let catalog = api::describe();
        let tool = catalog["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "source_language")
            .unwrap();
        let init = request(Method::Initialize, None, None, None).unwrap();
        assert_eq!(
            tool["inputSchema"]["properties"]["method"]["enum"],
            init["methods"]
        );
        assert_eq!(init["offset_encoding"], "utf-8");
        assert_eq!(
            request(Method::Open, Some(DRAFT), Some(7), None).unwrap(),
            json!({"version":7, "diagnostics":[]})
        );
        for broken in [
            DRAFT.replace("1:1 motif", "1:1 missing"),
            DRAFT.replace("F#3", "Q"),
            DRAFT.replace("Study\"", "Study"),
            DRAFT.replace("120", "999"),
            DRAFT.replace("finish", ""),
            DRAFT.replace("Keys", &"K".repeat(source::MAX_LINE)),
            String::new(),
        ] {
            let result = request(Method::Change, Some(&broken), Some(8), None).unwrap();
            assert_eq!(
                result,
                request(Method::Diagnostics, Some(&broken), Some(8), None).unwrap()
            );
            assert_eq!(result["version"], 8);
            let d: source::Diagnostic =
                serde_json::from_value(result["diagnostics"][0].clone()).unwrap();
            assert_eq!(
                format!("Line {}: {}", d.line, d.message),
                format::parse_with_id(&broken, "draft").err().unwrap()
            );
            assert_eq!(
                &broken[d.start..d.end],
                broken.lines().nth(d.line - 1).unwrap_or_default()
            );
        }
        assert_eq!(
            request(Method::Diagnostics, Some(DRAFT), Some(7), None).unwrap()["diagnostics"],
            json!([])
        );
        assert!(serde_json::from_value::<Command>(json!({
            "op":"source_language","method":"open","source":DRAFT,"version":7,"path":"not-opened.wav"
        })).is_err());
    }

    #[test]
    fn source_language_rejects_invalid_requests_and_echoes_byte_ranges() {
        for (method, source, version, offset) in [
            (Method::Initialize, Some("file"), None, None),
            (Method::Open, None, Some(1), None),
            (Method::Change, Some(DRAFT), None, None),
            (Method::Diagnostics, Some(DRAFT), Some(1), Some(0)),
            (Method::Completion, Some(DRAFT), Some(1), None),
            (Method::Hover, Some(DRAFT), Some(1), Some(1)),
            (Method::Hover, Some(DRAFT), Some(1), Some(usize::MAX)),
        ] {
            assert_eq!(
                request(method, source, version, offset).unwrap_err().0,
                "invalid"
            );
        }
        let too_long = " ".repeat(source::MAX_BYTES + 1);
        assert!(request(Method::Open, Some(&too_long), Some(1), None).is_err());
        let at = DRAFT.find("motif").unwrap();
        let hover = request(Method::Hover, Some(DRAFT), Some(11), Some(at)).unwrap();
        assert_eq!(hover["hover"]["declaration_line"], 10);
        assert_eq!(hover["hover"]["start"], at);
        let partial = DRAFT.replacen("motif", "mo", 1);
        let result = request(Method::Completion, Some(&partial), Some(12), Some(at + 2)).unwrap();
        assert_eq!(
            result,
            json!({"version":12,"items":[{"start":at,"end":at + 2,"text":"motif"}]})
        );
    }
}
