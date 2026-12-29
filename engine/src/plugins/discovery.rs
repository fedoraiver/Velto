//! Filesystem-only discovery. Never map an executable in the engine.
use super::*;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, Metadata},
    io::{self, Read, Seek, SeekFrom},
    path::Path,
};
use velto_protocol::plugins::PluginRole;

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
    if !path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("vst3"))
    {
        return Err(io::Error::other(
            "Expected a standalone Windows x64 plug-in file",
        ));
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
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "Expected a Windows x64 plug-in DLL",
        )
    };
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
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(PluginFormat::Vst2.extension()))
    {
        vst2_exports::check(&mut file, offset, &pe)?;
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

// The SDK writes an array to moduleinfo.json and uses '|' in PClassInfo2.
// A dual-purpose class (Fx|Instrument) has no single preferred placement.
pub(super) fn vst3_role<'a>(categories: impl IntoIterator<Item = &'a str>) -> PluginRole {
    let mut instrument = false;
    let mut effect = false;
    for category in categories {
        for token in category.split('|') {
            match token {
                "Instrument" => instrument = true,
                "Fx" => effect = true,
                "" => return PluginRole::Unknown,
                _ => (),
            }
        }
    }
    match (instrument, effect) {
        (true, false) => PluginRole::Instrument,
        (false, true) => PluginRole::Effect,
        _ => PluginRole::Unknown,
    }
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
            role: match &item["Sub Categories"] {
                Value::Array(tags) => {
                    vst3_role(tags.iter().map(|tag| tag.as_str().unwrap_or_default()))
                }
                Value::String(tags) => vst3_role([tags.as_str()]),
                _ => PluginRole::Unknown,
            },
            plugin_id: String::new(),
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
        if !valid(PluginFormat::Vst3, &class) {
            return Err(invalid());
        }
        result.push(class);
    }
    Ok(result)
}

fn entry(path: &Path, format: PluginFormat) -> PluginModule {
    let path = path.to_string_lossy().into_owned();
    PluginModule {
        format,
        id: format!("{:x}", Sha256::digest(path.as_bytes())),
        path,
        fingerprint: None,
        source: PluginSource::File,
        classes: vec![],
        duplicates: vec![],
        error: None,
    }
}

fn inspect(path: &Path, format: PluginFormat, cache: &Cache) -> Option<PluginModule> {
    let mut module = entry(path, format);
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
        // VST2 folders often contain unrelated support DLLs. Keep them out of
        // the catalog and never offer a native scan for a rejected image.
        Err(e)
            if format == PluginFormat::Vst2
                && matches!(
                    e.kind(),
                    io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof
                ) =>
        {
            return None;
        }
        Err(e) => module.error = Some(format!("Cannot inspect x64 module: {e}")),
    }
    Some(module)
}

pub(super) fn discover(roots: &[Root], cache: &Cache) -> PluginCatalog {
    let mut result = PluginCatalog {
        discovered: true,
        ..Default::default()
    };
    let mut seen = HashSet::new();
    let mut paths: Vec<_> = roots.iter().rev().cloned().collect();
    let mut remaining = 100_000;
    let mut class_budget = 16_384;
    while let Some((path, format)) = paths.pop() {
        if result.modules.len() == MAX_MODULES || remaining == 0 {
            result.error = Some("Plug-in directory or module limit reached".into());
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
                    ..entry(&path, format)
                });
                continue;
            }
        };
        if !seen.insert((path.clone(), format)) {
            continue;
        }
        let ext = path.extension().unwrap_or_default();
        if ext.eq_ignore_ascii_case(format.extension()) {
            if format == PluginFormat::Vst2 && !meta.is_file() {
                continue;
            }
            let Some(module) = inspect(&path, format, cache) else {
                continue;
            };
            if module.classes.len() > class_budget {
                result.error = Some("Plug-in catalog class limit reached".into());
                break;
            }
            class_budget -= module.classes.len();
            result.modules.push(module);
        } else if meta.is_dir()
            && !ext.eq_ignore_ascii_case("vst3")
            && !ext.eq_ignore_ascii_case("clap")
        {
            let mut children = Vec::new();
            match fs::read_dir(&path) {
                Ok(entries) => {
                    for child in entries {
                        match child {
                            Ok(child) => {
                                if paths.len() + children.len() >= remaining {
                                    result.error = Some("Plug-in directory limit reached".into());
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
                    ..entry(&path, format)
                }),
            }
            children.sort();
            paths.extend(children.into_iter().rev().map(|p| (p, format)));
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn module_info_uses_only_unambiguous_processor_categories() {
        for (categories, expected) in [
            (json!(["Instrument", "Synth"]), PluginRole::Instrument),
            (json!(["Fx", "Generator"]), PluginRole::Effect),
            (json!("Spatial|Fx"), PluginRole::Effect),
            (json!("Fx|Instrument"), PluginRole::Unknown),
            (json!(["Instrument", "Fx"]), PluginRole::Unknown),
            (json!(["Synth", "CustomFx"]), PluginRole::Unknown),
            (json!(["Instrument", 1]), PluginRole::Unknown),
            (json!(null), PluginRole::Unknown),
        ] {
            let doc = json!({"Classes": [{
                "Category": PROCESSOR,
                "CID": "00112233445566778899AABBCCDDEEFF",
                "Name": "Instrument Fx",
                "Sub Categories": categories,
            }]});
            let classes = parse(serde_json::to_vec(&doc).unwrap()).unwrap();
            assert_eq!(classes[0].role, expected, "{doc}");
        }
    }
}
