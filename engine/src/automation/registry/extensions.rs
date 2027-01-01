//! Validate the local package without loading or executing its image.
use super::Catalog;
use crate::scripts::rust::Extension;
use serde::{Deserialize, Serialize, de};
use sha2::{Digest, Sha256};
use std::{
    io::{self, Read},
    path::{Path, PathBuf},
};

const MAX_IMAGE: u64 = 64 * 1024 * 1024;
const INVALID_FILE: &str = "Expected a regular Rust binary inside the manifest directory.";

// Only this metadata is published by list_actions and describe_action.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Metadata {
    id: String,
    version: String,
    abi: u32,
    runtime: String,
}

// Serde's derived struct decoder also accepts positional arrays. Require
// named fields and keep duplicate-field detection on the original JSON map.
pub(super) fn metadata<'de, D: de::Deserializer<'de>>(
    input: D,
) -> Result<Option<Metadata>, D::Error> {
    struct Object;
    impl<'de> de::Visitor<'de> for Object {
        type Value = Metadata;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a Rust extension object")
        }

        fn visit_map<M: de::MapAccess<'de>>(self, map: M) -> Result<Metadata, M::Error> {
            Metadata::deserialize(de::value::MapAccessDeserializer::new(map))
        }
    }
    input.deserialize_map(Object).map(Some)
}

impl Metadata {
    pub(super) fn resolve(
        &self,
        manifest: &Path,
        relative: &str,
        pin: &str,
        catalog: &Catalog,
        verify_image: bool,
    ) -> Result<(Extension, &'static str), String> {
        if self.id.len() > 96
            || !self.id.starts_with(|c: char| c.is_ascii_alphanumeric())
            || !self
                .id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        {
            return Err("Invalid Rust extension ID.".into());
        }
        if self.version.split('.').count() != 3
            || !self.version.split('.').all(|part| {
                (part == "0" || !part.starts_with('0'))
                    && part.bytes().all(|b| b.is_ascii_digit())
                    && part.parse::<u32>().is_ok()
            })
        {
            return Err("Expected a numeric Rust extension version major.minor.patch.".into());
        }
        if self.abi != 1 {
            return Err("Unsupported Rust extension ABI.".into());
        }
        let (suffix, handler) = match self.runtime.as_str() {
            "wasm" => ("wasm", "rust_wasm"),
            #[cfg(target_os = "macos")]
            "native" => ("dylib", "rust_native"),
            #[cfg(not(target_os = "macos"))]
            "native" => ("dll", "rust_native"),
            "process" => ("exe", "rust_process"),
            _ => return Err("Unsupported Rust extension runtime.".into()),
        };
        if Path::new(relative).extension().and_then(|s| s.to_str()) != Some(suffix)
            || !relative.split('/').all(component)
        {
            return Err("Expected a relative binary path matching the Rust runtime.".into());
        }
        if pin.len() != 64
            || !pin
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
        {
            return Err("Expected a lowercase SHA-256 for the Rust binary.".into());
        }
        let path = binary_path(manifest, relative)?;
        // A combined manifest can contain several packages, each with one
        // identity and one pinned file shared by all its actions.
        for prior in catalog
            .values()
            .filter_map(|action| action.extension.as_ref())
        {
            if prior.id == self.id || prior.path == path {
                if prior.id != self.id
                    || prior.path != path
                    || prior.runtime != self.runtime
                    || prior.version != self.version
                    || prior.sha256 != pin
                {
                    return Err("Conflicting Rust extension identity or binary.".into());
                }
                return Ok((prior.clone(), handler));
            }
        }
        verify(&path, pin, verify_image)?;
        Ok((
            Extension {
                path,
                sha256: pin.into(),
                runtime: self.runtime.clone(),
                id: self.id.clone(),
                version: self.version.clone(),
            },
            handler,
        ))
    }
}

fn component(part: &str) -> bool {
    if part.is_empty()
        || part.ends_with(['.', ' '])
        || !part
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._- ".contains(&b))
    {
        return false;
    }
    let stem = part
        .split('.')
        .next()
        .unwrap()
        .trim_end()
        .to_ascii_uppercase();
    !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        && !matches!(
            stem.as_bytes(),
            [b'C', b'O', b'M', b'0'..=b'9'] | [b'L', b'P', b'T', b'0'..=b'9']
        )
}

fn binary_path(manifest: &Path, relative: &str) -> Result<PathBuf, String> {
    let manifest = std::path::absolute(manifest).map_err(|_| INVALID_FILE)?;
    let mut path = manifest
        .parent()
        .ok_or(INVALID_FILE)?
        .canonicalize()
        .map_err(|_| INVALID_FILE)?;
    for part in relative.split('/') {
        path.push(part);
        let metadata = path.symlink_metadata().map_err(|_| INVALID_FILE)?;
        if crate::plugin_state::resources::linked(&metadata) {
            return Err(INVALID_FILE.into());
        }
    }
    if path.canonicalize().map_err(|_| INVALID_FILE)? != path {
        return Err(INVALID_FILE.into());
    }
    Ok(path)
}

fn verify(path: &Path, pin: &str, verify_image: bool) -> Result<(), String> {
    let file = crate::package_workspace::regular_member(path).map_err(|_| INVALID_FILE)?;
    crate::media::access::check_handle(&file, path).map_err(|_| INVALID_FILE)?;
    let size = file.metadata().map_err(|_| INVALID_FILE)?.len();
    if !(1..=MAX_IMAGE).contains(&size) {
        return Err("Expected a nonempty Rust binary of at most 64 MiB.".into());
    }
    if verify_image {
        #[cfg(target_os = "macos")]
        if path.extension().is_some_and(|suffix| suffix == "dylib") {
            // Inspect the pinned descriptor without executing code. Rewind it
            // so the digest still covers every byte, including the header.
            let mut reader = io::BufReader::new(&file);
            Extension::validate_dylib(&mut reader, size)?;
            io::Seek::rewind(&mut reader).map_err(|_| INVALID_FILE)?;
        }
        let mut hash = Sha256::new();
        if io::copy(&mut file.take(size + 1), &mut hash).map_err(|_| INVALID_FILE)? != size
            || format!("{:x}", hash.finalize()) != pin
        {
            return Err("Rust binary SHA-256 mismatch. Review the extension again.".into());
        }
    }
    Ok(())
}
