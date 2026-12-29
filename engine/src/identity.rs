//! Project IDs scope the existing track, placement and note IDs. Forking a
//! project changes just its header, leaving all internal references intact.

use crate::{edit::Edit, model::Project};

/// Compare the resolved project and settings paths without sending them to another process.
#[cfg(all(windows, target_arch = "x86_64"))]
pub(crate) fn path_key(path: &std::path::Path) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    Sha256::digest(path.as_os_str().as_encoded_bytes()).into()
}

pub fn fresh() -> String {
    format!("p_{:032x}", rand::random::<u128>())
}

/// The caller supplies validated Velto text. Keep the original spacing, line
/// endings, leading comments and even a comment attached to the final token.
pub fn set(source: &mut String, id: &str) {
    let mut offset = 0;
    for line in source.split_inclusive('\n') {
        let header = line.split("//").next().unwrap().trim_end();
        if header.is_empty() {
            offset += line.len();
            continue;
        }
        let end = offset + header.len();
        if let Some(old) = header.split_whitespace().nth(3) {
            source.replace_range(end - old.len()..end, id);
        } else {
            source.insert_str(end, &format!(" id {id}"));
        }
        return;
    }
}

pub fn independent(source: &str) -> String {
    let mut text = source.to_owned();
    set(&mut text, &fresh());
    text
}

pub fn persist(project: &Project, mut source: String) -> Edit {
    if !project.id_persisted {
        set(&mut source, &project.id);
    }
    Edit {
        source,
        select: None,
    }
}
