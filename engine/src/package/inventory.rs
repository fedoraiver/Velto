//! Select paths from project references, never by walking the workspace.
use super::*;
use crate::{
    format,
    media::access::MAX_BYTES,
    plugin_state,
    plugin_state::resources::Resource,
    resource_pool::{Content, Pool},
};
use std::collections::BTreeSet;

const MAX_PROJECT: u64 = 4 * MIB;
const MAX_POOL: u64 = 64 * MIB;

fn hex(name: &str) -> bool {
    name.len() == 64 && name.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
}

fn media_path(path: &str) -> bool {
    let Some(name) = path.strip_prefix("Media/") else {
        return false;
    };
    let Some((stem, ext)) = name.rsplit_once('.') else {
        return false;
    };
    // Portable names must remain single ordinary components on Windows too.
    // In particular reject device names, alternate data streams and 8.3 aliases.
    let first = stem
        .split('.')
        .next()
        .unwrap()
        .trim_end()
        .to_ascii_uppercase();
    name.len() <= 255
        && !first.is_empty()
        && !matches!(
            first.as_str(),
            "CON" | "NUL" | "PRN" | "AUX" | "CONIN$" | "CONOUT$"
        )
        && !first
            .strip_prefix("COM")
            .or_else(|| first.strip_prefix("LPT"))
            .is_some_and(|n| {
                matches!(
                    n,
                    "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
        && !name
            .chars()
            .any(|c| c.is_control() || r#"\/:*?"<>|~"#.contains(c))
        && matches!(ext.to_ascii_lowercase().as_str(), "wav" | "aif" | "aiff")
}

impl Header {
    /// Check every name and quota before creating the first workspace file.
    pub(super) fn validate(&self) -> io::Result<u64> {
        if self.version != VERSION || !matches!(self.media_mode.as_str(), "copy" | "symlink") {
            return Err(invalid("Unsupported package version or media mode."));
        }
        if self.files.len() > MAX_FILES {
            return Err(invalid("Too many package entries."));
        }
        let mut names = BTreeSet::new();
        let mut media = 0;
        let mut media_bytes = 0;
        let mut blobs = 0;
        let mut manifest = false;
        let mut total = 0;
        for Member { path, bytes } in &self.files {
            if path.len() > 261 || !names.insert(path.to_uppercase()) {
                return Err(invalid("Duplicate or overlong package path."));
            }
            let limit = if path == PROJECT {
                MAX_PROJECT
            } else if path == LINKS && self.media_mode == "symlink" {
                MAX_LINKS
            } else if (self.media_mode == "copy" && media_path(path)) || freeze_path(path) {
                media += 1;
                MAX_BYTES
            } else if let Some(file) = path.strip_prefix(".velto-resources/") {
                if file.strip_suffix(".blob").is_some_and(hex) {
                    if *bytes > MAX_POOL {
                        return Err(invalid("A package resource exceeds 64 MiB."));
                    }
                    blobs += bytes;
                } else if !manifest
                    && file
                        .strip_prefix("pool-")
                        .and_then(|s| s.strip_suffix(".json"))
                        .is_some_and(hex)
                {
                    manifest = true;
                } else {
                    return Err(invalid("Unexpected package resource path."));
                }
                MAX_POOL
            } else {
                return Err(invalid("Unexpected package path or entry type."));
            };
            if *bytes > limit {
                return Err(invalid("A package entry exceeds its size limit."));
            }
            // All additions are bounded by MAX_FILES times the per-file limit.
            if path.starts_with("Media/") {
                media_bytes += bytes;
            }
            total += bytes;
        }
        if !names.contains(&PROJECT.to_uppercase())
            || names.contains(&LINKS.to_uppercase()) != (self.media_mode == "symlink")
            || media > MAX_MEDIA
            || media_bytes > MAX_MEDIA_BYTES
            || blobs > 256 * MIB
        {
            return Err(invalid("Missing required files or package quota exceeded."));
        }
        Ok(total)
    }
}

// Pool::open validates ownership, schema, unique IDs and allowed versions.
// From those same bytes we need only the retained Content dependencies.
#[derive(Deserialize)]
struct Manifest {
    entries: BTreeMap<String, Versions>,
}

#[derive(Deserialize)]
struct Versions {
    versions: Vec<Content>,
}

pub(super) fn read(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let mut bytes = vec![];
    files::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(invalid("Package metadata exceeds its size limit."));
    }
    Ok(bytes)
}

fn blob(files: &mut BTreeMap<String, u64>, key: &Resource) -> io::Result<()> {
    let key_text = key.to_string();
    let digest = key_text.rsplit(':').next().unwrap();
    let name = format!("{RESOURCES}/{digest}.blob");
    let len = key.len() as u64;
    if files.insert(name, len).is_some_and(|other| other != len) || files.len() > MAX_FILES {
        return Err(invalid("Inconsistent or excessive package resources."));
    }
    Ok(())
}

pub(super) fn select(
    root: &Path,
    mode: &str,
    pending: Option<(&str, u64)>,
) -> io::Result<(Header, Index)> {
    select_with_media(root, mode, pending, &|name| root.join(name))
}

pub(super) fn select_with_media(
    root: &Path,
    mode: &str,
    pending: Option<(&str, u64)>,
    member_path: &impl Fn(&str) -> PathBuf,
) -> io::Result<(Header, Index)> {
    let path = root.join(PROJECT);
    let source = read(&path, MAX_PROJECT)?;
    let text = std::str::from_utf8(&source).map_err(|_| invalid("Invalid UTF-8 project."))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let (project, states) = format::parse_with_states(text).map_err(invalid)?;
    let mut files = BTreeMap::from([(PROJECT.to_owned(), source.len() as u64)]);
    let mut expected = Index::from([(PathBuf::from(PROJECT), Sha256::digest(&source).into())]);
    let mut media = BTreeSet::new();
    for source in &project.media {
        media.insert(source.path.clone());
    }
    for key in plugin_state::referenced_resources(&states) {
        blob(&mut files, key)?;
    }
    let stamp = Pool::open(&path, &project, text, &states)?.manifest_stamp();
    if let Some(stamp) = stamp {
        let owner = if project.id_persisted {
            format!("project:{}", project.id)
        } else {
            format!("file:{PROJECT}")
        };
        let name = format!("{RESOURCES}/pool-{:x}.json", Sha256::digest(owner));
        let bytes = read(&root.join(&name), MAX_POOL)?;
        if Sha256::digest(&bytes)[..] != stamp {
            return Err(invalid("The package resource manifest changed."));
        }
        let manifest: Manifest = serde_json::from_slice(&bytes)?;
        expected.insert(PathBuf::from(&name), stamp);
        files.insert(name, bytes.len() as u64);
        for versions in manifest.entries.into_values() {
            for version in versions.versions {
                for key in version.dependencies() {
                    blob(&mut files, key)?;
                }
                if let Content::Media { path, .. } = version {
                    media.insert(path);
                }
            }
        }
    }
    if let Some((name, bytes)) = pending
        && (!freeze_path(name) || bytes == 0 || bytes > MAX_BYTES || !media.insert(name.to_owned()))
    {
        return Err(invalid("Expected a new package freeze within 256 MiB."));
    }
    if media.len() > MAX_MEDIA || media.iter().any(|p| !media_path(p)) {
        return Err(invalid("Expected at most 4096 portable Media files."));
    }
    // Check the descriptor against both live and retained references. Never
    // open a link destination or its external source to build this inventory.
    let mut media_bytes = match mode {
        "copy" => 0,
        "symlink" => {
            let (links, bytes) = links::Manifest::read(root, media.iter().map(String::as_str))?;
            expected.insert(PathBuf::from(LINKS), Sha256::digest(&bytes).into());
            files.insert(LINKS.to_owned(), bytes.len() as u64);
            links.files.iter().map(|file| file.bytes).sum::<u64>()
        }
        _ => return Err(invalid("Expected copy or symlink media mode.")),
    };
    for name in media {
        if mode == "symlink" && !freeze_path(&name) {
            continue;
        }
        let len = match pending {
            Some((path, bytes)) if path == name => bytes,
            _ => files::open(&member_path(&name))?.metadata()?.len(),
        };
        if len > MAX_BYTES
            || (freeze_path(&name) && len == 0)
            || len > MAX_MEDIA_BYTES - media_bytes
        {
            return Err(invalid(
                "Invalid media size or package media quota exceeded.",
            ));
        }
        media_bytes += len;
        files.insert(name, len);
    }
    let header = Header {
        version: VERSION,
        media_mode: mode.to_owned(),
        files: files
            .into_iter()
            .map(|(path, bytes)| Member { path, bytes })
            .collect(),
    };
    Ok((header, expected))
}

pub(super) fn verify(expected: &Index, index: &Index) -> io::Result<()> {
    if expected
        .iter()
        .any(|(path, digest)| index.get(path) != Some(digest))
    {
        return Err(invalid(
            "The project or its manifest changed during packaging.",
        ));
    }
    for (path, digest) in index {
        if path.extension().is_some_and(|ext| ext == "blob") {
            let hash = sha2::digest::Output::<Sha256>::from(*digest);
            if path.file_stem().unwrap() != format!("{hash:x}").as_str() {
                return Err(invalid("The package contains a corrupt resource blob."));
            }
        }
    }
    Ok(())
}
