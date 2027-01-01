//! Replace only the declaration payload. Keep indentation, adjacent comments,
//! the terminating newline and every unrelated byte of the project intact.
use super::{Edit, code};
use crate::model::{Project, modulation::Modulation, parameters::ParameterValue, source::MAX_LINE};

pub(crate) fn replace(
    project: &Project,
    source: &str,
    modulation: Modulation,
) -> Result<Edit, String> {
    modulation.plan(project)?;
    let mut result = source.to_owned();
    if modulation != project.modulation {
        let json = serde_json::to_string(&modulation).map_err(|e| e.to_string())?;
        let newline = if source.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let mut offset = 0;
        let mut found = false;
        for line in source.split_inclusive('\n') {
            let body = code(line);
            match body.split_whitespace().next() {
                Some("modulation") => {
                    let start = offset + line.len() - line.trim_start().len();
                    let end = start + body.len();
                    let payload = body["modulation".len()..].trim_start();
                    let at = end - payload.len();
                    if line.trim_end_matches(['\r', '\n']).len() - payload.len() + json.len()
                        > MAX_LINE
                    {
                        return Err("Modulation declaration exceeds 16 KiB.".into());
                    }
                    result.replace_range(at..end, &json);
                    found = true;
                    break;
                }
                Some("finish") => {
                    let declaration = format!("modulation {json}");
                    if declaration.len() > MAX_LINE {
                        return Err("Modulation declaration exceeds 16 KiB.".into());
                    }
                    result.insert_str(offset, &format!("{declaration}{newline}"));
                    found = true;
                    break;
                }
                _ => offset += line.len(),
            }
        }
        if !found {
            return Err("Missing 'finish' at the end of the project.".into());
        }
    }
    Ok(Edit {
        source: result,
        select: None,
    })
}

pub(crate) fn set(
    project: &Project,
    source: &str,
    address: &str,
    value: ParameterValue,
) -> Result<Edit, String> {
    let mut patch = project.modulation.clone();
    patch.set_parameter(address, value)?;
    replace(project, source, patch)
}

#[cfg(test)]
mod tests;
