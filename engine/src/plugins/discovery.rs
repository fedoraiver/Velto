//! Filesystem-only discovery. Never map an executable in the engine.
use super::*;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, Metadata},
    io::{self, Read, Seek, SeekFrom},
    path::Path,
};

const MAX_MODULES: usize = 8192;
const MAX_METADATA: u64 = 4 * 1024 * 1024;

fn is_link(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0 // FILE_ATTRIBUTE_REPARSE_POINT includes junctions.
    }
    #[cfg(not(windows))]
    meta.is_symlink()
}

fn checked(path: &Path) -> io::Result<Metadata> {
    let meta = path.symlink_metadata()?;
    if is_link(&meta) {
        return Err(io::Error::other("Linked paths are not scanned"));
    }
    Ok(meta)
}

fn package_binary(path: &Path) -> io::Result<PathBuf> {
    if checked(path)?.is_file() {
        return Ok(path.to_owned());
    }
    let contents = path.join("Contents");
    checked(&contents)?;
    let arch = contents.join("x86_64-win");
    checked(&arch)?;
    let binary = arch.join(path.file_name().ok_or(io::ErrorKind::InvalidInput)?);
    checked(&binary)?;
    Ok(binary)
}

/// Keep the deny-write/delete handle open through LoadLibraryExW in the child.
pub(super) fn open_binary(path: &Path) -> io::Result<(PathBuf, File, String)> {
    let binary = package_binary(path)?;
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1);
    }
    let mut file = options.open(&binary)?;
    let mut dos = [0; 64];
    let mut pe = [0; 26];
    let invalid = || io::Error::other("Expected a Windows x64 VST3 DLL");
    file.read_exact(&mut dos).map_err(|_| invalid())?;
    if &dos[..2] != b"MZ" {
        return Err(invalid());
    }
    let offset = u32::from_le_bytes(dos[60..].try_into().unwrap());
    file.seek(SeekFrom::Start(offset.into()))?;
    file.read_exact(&mut pe).map_err(|_| invalid())?;
    if &pe[..6] != b"PE\0\0\x64\x86" || pe[23] & 0x20 == 0 || pe[24..] != [0x0b, 2] {
        return Err(invalid());
    }
    file.rewind()?;
    let mut hash = Sha256::new();
    io::copy(&mut file, &mut hash)?;
    Ok((binary, file, format!("{:x}", hash.finalize())))
}

fn metadata(path: &Path) -> Result<Option<Vec<PluginClass>>, String> {
    let contents = path.join("Contents");
    let resources = contents.join("Resources");
    let read = |directory: &Path| -> io::Result<Vec<u8>> {
        checked(directory)?;
        let file = directory.join("moduleinfo.json");
        if checked(&file)?.len() > MAX_METADATA {
            return Err(io::Error::other("moduleinfo.json exceeds 4 MiB"));
        }
        let mut bytes = Vec::new();
        File::open(file)?
            .take(MAX_METADATA + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() > MAX_METADATA as usize {
            return Err(io::Error::other("moduleinfo.json exceeds 4 MiB"));
        }
        Ok(bytes)
    };
    for directory in [resources, contents] {
        match read(&directory) {
            Ok(bytes) => return parse(bytes).map(Some),
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(None)
}

fn parse(mut bytes: Vec<u8>) -> Result<Vec<PluginClass>, String> {
    // The SDK examples include trailing commas. Preserve escaped quotes and literal ",}".
    let mut quoted = false;
    let mut escape = false;
    let mut last = None;
    for i in 0..bytes.len() {
        let b = bytes[i];
        if quoted {
            if !escape && b == b'"' {
                quoted = false;
            }
            escape = !escape && b == b'\\';
        } else if b == b'"' {
            quoted = true;
        } else if matches!(b, b'}' | b']')
            && let Some(j) = last
            && bytes[j] == b','
        {
            bytes[j] = b' ';
        }
        if !b.is_ascii_whitespace() {
            last = Some(i);
        }
    }
    let invalid = || "Invalid moduleinfo.json processor metadata".to_owned();
    let doc: Value = serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))
        .map_err(|_| invalid())?;
    let classes = doc["Classes"].as_array().ok_or_else(invalid)?;
    if classes.len() > MAX_CLASSES {
        return Err(invalid());
    }
    let mut result = Vec::new();
    for item in classes {
        if item["Category"] != PROCESSOR {
            continue;
        }
        let class = PluginClass {
            cid: item["CID"]
                .as_str()
                .ok_or_else(invalid)?
                .to_ascii_uppercase(),
            name: item["Name"].as_str().ok_or_else(invalid)?.into(),
            vendor: item["Vendor"]
                .as_str()
                .or_else(|| doc["Factory Info"]["Vendor"].as_str())
                .unwrap_or_default()
                .into(),
        };
        if !valid(&class) {
            return Err(invalid());
        }
        result.push(class);
    }
    Ok(result)
}

fn entry(path: &Path) -> PluginModule {
    let path = path.to_string_lossy().into_owned();
    PluginModule {
        id: format!("{:x}", Sha256::digest(path.as_bytes())),
        path,
        fingerprint: None,
        source: PluginSource::File,
        classes: vec![],
        duplicates: vec![],
        error: None,
    }
}

fn inspect(path: &Path, cache: &Cache) -> PluginModule {
    let mut module = entry(path);
    match open_binary(path) {
        Ok((binary, _, fingerprint)) => {
            module.fingerprint = Some(fingerprint);
            cache.apply(&mut module);
            if binary != path && module.source != PluginSource::Cache {
                match metadata(path) {
                    Ok(Some(classes)) => {
                        module.source = PluginSource::ModuleInfo;
                        module.classes = classes;
                    }
                    Ok(None) => (),
                    Err(e) => module.error = Some(e),
                }
            }
        }
        Err(e) => module.error = Some(format!("Cannot inspect x64 module: {e}")),
    }
    module
}

pub(super) fn discover(roots: &[PathBuf], cache: &Cache) -> PluginCatalog {
    let mut result = PluginCatalog {
        discovered: true,
        ..Default::default()
    };
    let mut seen = HashSet::new();
    let mut paths: Vec<_> = roots.iter().rev().cloned().collect();
    let mut remaining = 100_000;
    let mut class_budget = 16_384;
    while let Some(path) = paths.pop() {
        if result.modules.len() == MAX_MODULES || remaining == 0 {
            result.error = Some("VST3 directory or module limit reached".into());
            break;
        }
        remaining -= 1;
        let visit = || -> io::Result<_> {
            let meta = checked(&path)?;
            let canonical = path.canonicalize()?;
            if canonical.to_str().is_none() {
                return Err(io::Error::other("Invalid Unicode path"));
            }
            Ok((canonical, meta))
        };
        let (path, meta) = match visit() {
            Ok(v) => v,
            Err(e) => {
                result.modules.push(PluginModule {
                    error: Some(e.to_string()),
                    ..entry(&path)
                });
                continue;
            }
        };
        if !seen.insert(path.clone()) {
            continue;
        }
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("vst3"))
        {
            let module = inspect(&path, cache);
            if module.classes.len() > class_budget {
                result.error = Some("VST3 catalog class limit reached".into());
                break;
            }
            class_budget -= module.classes.len();
            result.modules.push(module);
        } else if meta.is_dir() {
            let mut children = Vec::new();
            match fs::read_dir(&path) {
                Ok(entries) => {
                    for child in entries {
                        match child {
                            Ok(child) => {
                                if paths.len() + children.len() >= remaining {
                                    result.error = Some("VST3 directory limit reached".into());
                                    break;
                                }
                                children.push(child.path());
                            }
                            Err(e) => result.error = Some(e.to_string()),
                        }
                    }
                }
                Err(e) => result.modules.push(PluginModule {
                    error: Some(e.to_string()),
                    ..entry(&path)
                }),
            }
            children.sort();
            paths.extend(children.into_iter().rev());
        }
    }
    result
}
