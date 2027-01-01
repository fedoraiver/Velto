use super::{Parsed, Project, Reader};
use crate::model::modulation::Modulation;

pub(super) fn read_line(r: &mut Reader<'_>, project: &mut Project) -> Parsed<()> {
    let mut stream = serde_json::Deserializer::from_str(r.rest).into_iter::<Modulation>();
    project.modulation = stream
        .next()
        .ok_or("Expected a modulation object.")?
        .map_err(|e| format!("Invalid modulation declaration: {e}"))?;
    // Leave the usual trailing-text and inline-comment checks to Reader.
    r.rest = r.rest[stream.byte_offset()..].trim_start();
    Ok(())
}
