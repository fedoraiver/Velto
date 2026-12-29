//! Shared wire checks for packages and collected folders. Descriptors remain
//! inert until the session separately validates and authorizes each original.
use super::{MAX_LINKS, MAX_MEDIA, MAX_MEDIA_BYTES, freeze_path};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, io, path::Path};

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct File {
    pub(crate) source: String,
    pub(crate) path: String,
    pub(crate) bytes: u64,
    pub(crate) fingerprint: String,
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Manifest {
    pub(crate) version: u32,
    pub(crate) files: Vec<File>,
}

pub(crate) fn malformed() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "Invalid .velto-links.json media manifest.",
    )
}

// Number just the links, independently of the order of embedded copies.
fn valid_target(path: &str, index: usize) -> bool {
    let Some((stem, ext)) = path
        .strip_prefix(&format!("Media/{:04}-", index + 1))
        .and_then(|name| name.rsplit_once('.'))
    else {
        return false;
    };
    matches!(ext, "wav" | "aif" | "aiff")
        && (1..=48).contains(&stem.chars().count())
        && stem
            .chars()
            .all(|c| c.is_alphanumeric() || "-_ ".contains(c))
}

impl Manifest {
    pub(crate) fn validate(&self) -> io::Result<()> {
        if self.version != 1 || self.files.len() > MAX_MEDIA {
            return Err(malformed());
        }
        let mut total = 0;
        for (index, file) in self.files.iter().enumerate() {
            if !valid_target(&file.path, index)
                || !crate::media::is_anchored(&file.source)
                || crate::media::validate_path(&file.source).is_err()
                || file.source.split(['/', '\\']).any(|part| part == "..")
                || !Path::new(&file.source).extension().is_some_and(|ext| {
                    ["wav", "aif", "aiff"]
                        .iter()
                        .any(|s| ext.eq_ignore_ascii_case(s))
                })
                || file.bytes > crate::media::access::MAX_BYTES
                || file.fingerprint.len() != 64
                || !file
                    .fingerprint
                    .bytes()
                    .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            {
                return Err(malformed());
            }
            total += file.bytes;
        }
        if total > MAX_MEDIA_BYTES {
            return Err(malformed());
        }
        Ok(())
    }

    pub(crate) fn decode<'a>(
        bytes: &[u8],
        media: impl Iterator<Item = &'a str>,
    ) -> io::Result<Self> {
        if bytes.len() as u64 > MAX_LINKS {
            return Err(malformed());
        }
        let index: Self = serde_json::from_slice(bytes).map_err(|_| malformed())?;
        index.validate()?;
        let mut expected: BTreeSet<_> = media
            .filter(|s| s.starts_with("Media/") && !freeze_path(s))
            .collect();
        for file in &index.files {
            if !expected.remove(file.path.as_str()) {
                return Err(malformed());
            }
        }
        if !expected.is_empty() {
            return Err(malformed());
        }
        Ok(index)
    }

    pub(crate) fn read<'a>(
        root: &Path,
        media: impl Iterator<Item = &'a str>,
    ) -> io::Result<(Self, Vec<u8>)> {
        let bytes = super::inventory::read(&root.join(super::LINKS), MAX_LINKS)?;
        Ok((Self::decode(&bytes, media)?, bytes))
    }
}
