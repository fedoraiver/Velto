//! Filesystem-only discovery. Never map an executable in the engine.
use super::*;
use sha2::{Digest, Sha256};
#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
use std::fs::File;
use std::{
    fs::{self, Metadata},
    io::{self, Read},
    path::Path,
};
use velto_protocol::plugins::PluginRole;

pub(super) const MAX_MODULES: usize = 8192;
const MAX_METADATA: u64 = 4 * 1024 * 1024;
const LINK_ERROR: &str = "Linked paths are not scanned";

pub(super) fn is_link(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0 // FILE_ATTRIBUTE_REPARSE_POINT includes junctions.
    }
    #[cfg(not(windows))]
    meta.is_symlink()
}

fn unlinked_metadata(path: &Path) -> io::Result<Option<Metadata>> {
    let meta = path.symlink_metadata()?;
    Ok((!is_link(&meta)).then_some(meta))
}

pub(super) fn checked(path: &Path) -> io::Result<Metadata> {
    unlinked_metadata(path)?.ok_or_else(|| io::Error::other(LINK_ERROR))
}

fn extension(format: PluginFormat) -> &'static str {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) && format == PluginFormat::Vst2 {
        "vst"
    } else {
        format.extension()
    }
}

pub(super) fn module_format(path: &Path) -> Result<PluginFormat, String> {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    if let Some((format, _)) = macos::registry::key(path) {
        return Ok(format);
    }
    [PluginFormat::Vst3, PluginFormat::Clap, PluginFormat::Vst2]
        .into_iter()
        .find(|&format| {
            path.is_absolute()
                && path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case(extension(format)))
        })
        .ok_or_else(|| "Invalid plug-in module path or format".into())
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub(super) use super::macos::{Pin, open_binary};
#[cfg(all(windows, target_arch = "x86_64"))]
pub(super) type Pin = File;
#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
pub(super) fn package_binary(path: &Path) -> io::Result<PathBuf> {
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

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
/// Keep the deny-write/delete handle open through LoadLibraryExW in the child.
pub(super) fn open_binary(path: &Path) -> io::Result<(PathBuf, File, String)> {
    let (binary, mut file) = lock_binary(path)?;
    let hash = fingerprint_binary(&binary, &mut file)?;
    Ok((binary, file, hash))
}

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
pub(super) fn lock_binary(path: &Path) -> io::Result<(PathBuf, File)> {
    let binary = package_binary(path)?;
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1);
        #[cfg(target_arch = "x86_64")]
        options.custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(&binary)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || is_link(&metadata) {
        return Err(io::Error::other("Expected an unlinked plug-in file"));
    }
    Ok((binary, file))
}

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
/// Validate and hash the same freshly opened handle. VST2 has an extra export check.
pub(super) fn fingerprint_binary(path: &Path, file: &mut File) -> io::Result<String> {
    #[cfg(all(test, windows, target_arch = "x86_64"))]
    index::tests::fingerprinted(path);
    use std::io::{Seek, SeekFrom};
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
        vst2_exports::check(file, offset, &pe)?;
    }
    file.rewind()?;
    let mut hash = Sha256::new();
    io::copy(file, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}

fn metadata(path: &Path) -> io::Result<Option<Vec<PluginClass>>> {
    let contents = path.join("Contents");
    let resources = contents.join("Resources");
    let read = |directory: &Path| -> io::Result<Vec<u8>> {
        checked(directory)?;
        let file = directory.join("moduleinfo.json");
        if checked(&file)?.len() > MAX_METADATA {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "moduleinfo.json exceeds 4 MiB",
            ));
        }
        let mut bytes = Vec::new();
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        let input = macos::regular(&file)?;
        #[cfg(all(windows, target_arch = "x86_64"))]
        let input = index::files::read(&file)?;
        #[cfg(not(any(
            all(target_os = "macos", target_arch = "aarch64"),
            all(windows, target_arch = "x86_64")
        )))]
        let input = File::open(file)?;
        input.take(MAX_METADATA + 1).read_to_end(&mut bytes)?;
        if bytes.len() > MAX_METADATA as usize {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "moduleinfo.json exceeds 4 MiB",
            ));
        }
        Ok(bytes)
    };
    for directory in [resources, contents] {
        match read(&directory) {
            Ok(bytes) => {
                return parse(bytes)
                    .map(Some)
                    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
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

pub(super) fn module_id(path: &str) -> String {
    format!("{:x}", Sha256::digest(path.as_bytes()))
}

fn entry(path: &Path, format: PluginFormat) -> PluginModule {
    let path = path.to_string_lossy().into_owned();
    PluginModule {
        scan: None,
        format,
        id: module_id(&path),
        path,
        fingerprint: None,
        source: PluginSource::File,
        classes: vec![],
        duplicates: vec![],
        error: None,
    }
}

// The second result distinguishes complete inspection (including invalid data)
// from an I/O failure that must not be cached as a stable rejection.
pub(super) fn inspect(
    path: &Path,
    format: PluginFormat,
    cache: Option<&Cache>,
) -> (Option<PluginModule>, bool) {
    let mut module = entry(path, format);
    let mut complete = true;
    match open_binary(path) {
        Ok((binary, _, fingerprint)) => {
            module.fingerprint = Some(fingerprint);
            if let Some(cache) = cache {
                cache.apply(&mut module);
            }
            if format == PluginFormat::Vst3
                && binary != path
                && module.source == PluginSource::Cache
                && module.error.is_some()
            {
                // Static package identities can still explain a failed scan.
                // Keep the native error, source and eligibility intact.
                if let Ok(Some(classes)) = metadata(path) {
                    module.classes = classes;
                }
            } else if format == PluginFormat::Vst3
                && binary != path
                && module.source != PluginSource::Cache
            {
                match metadata(path) {
                    Ok(Some(classes)) => {
                        module.source = PluginSource::ModuleInfo;
                        module.classes = classes;
                    }
                    Ok(None) => (),
                    Err(e) => {
                        complete = e.kind() == io::ErrorKind::InvalidData;
                        module.error = Some(e.to_string());
                    }
                }
            }
        }
        // VST2 folders often contain unrelated support DLLs. Keep them out of
        // the catalog and never offer a native scan for a rejected image.
        Err(e)
            if !cfg!(all(target_os = "macos", target_arch = "aarch64"))
                && format == PluginFormat::Vst2
                && matches!(
                    e.kind(),
                    io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof
                ) =>
        {
            return (None, true);
        }
        Err(e) => {
            complete = matches!(
                e.kind(),
                io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof
            );
            module.error = Some(format!("Cannot inspect plug-in module: {e}"));
        }
    }
    (Some(module), complete)
}

// A linked support directory is neither a module nor a directory to descend into.
// Keep diagnostics for blocked search roots and plug-in candidates.
fn linked_entry(path: &Path, format: PluginFormat, is_root: bool) -> Option<PluginModule> {
    let ext = path.extension().unwrap_or_default();
    if !is_root
        && ![PluginFormat::Vst3, PluginFormat::Clap, PluginFormat::Vst2]
            .iter()
            .any(|f| ext.eq_ignore_ascii_case(extension(*f)))
    {
        return None;
    }
    Some(PluginModule {
        error: Some(LINK_ERROR.into()),
        ..entry(path, format)
    })
}

#[cfg(any(test, not(all(windows, target_arch = "x86_64"))))]
pub(super) fn discover(roots: &[Root], cache: &Cache) -> PluginCatalog {
    walk(roots, |path, format| inspect(path, format, Some(cache)).0).0
}

pub(super) fn walk(
    roots: &[Root],
    mut candidate: impl FnMut(&Path, PluginFormat) -> Option<PluginModule>,
) -> (PluginCatalog, bool) {
    // Local diagnostics are useful to this caller, but a partial walk
    // cannot establish which entries disappeared from the saved catalog.
    let mut complete = true;
    #[cfg(all(test, windows, target_arch = "x86_64"))]
    index::tests::walked();
    #[cfg(all(windows, target_arch = "x86_64"))]
    let mut parents = index::files::Pins::default();
    let mut result = PluginCatalog {
        discovered: true,
        ..Default::default()
    };
    let mut seen = HashSet::new();
    let mut paths: Vec<_> = roots
        .iter()
        .rev()
        .filter(|(_, format)| !format.is_audio_unit())
        .map(|(path, format)| (path.clone(), *format, true))
        .collect();
    let mut remaining = 100_000;
    let mut class_budget = 16_384;
    while let Some((path, format, is_root)) = paths.pop() {
        if result.modules.len() == MAX_MODULES || remaining == 0 {
            result.error = Some("Plug-in directory or module limit reached".into());
            break;
        }
        remaining -= 1;
        let visit = (|| -> io::Result<_> {
            #[cfg(all(windows, target_arch = "x86_64"))]
            parents.parents(&path)?;
            let Some(meta) = unlinked_metadata(&path)? else {
                return Ok(None);
            };
            #[cfg(all(windows, target_arch = "x86_64"))]
            let canonical = if is_root {
                index::files::root(&path, &mut parents)?
            } else {
                if meta.is_dir() {
                    parents.directory(&path)?;
                }
                path.clone()
            };
            #[cfg(not(all(windows, target_arch = "x86_64")))]
            let canonical = path.canonicalize()?;
            if canonical.to_str().is_none() {
                return Err(io::Error::other("Invalid Unicode path"));
            }
            Ok(Some((canonical, meta)))
        })();
        let (path, meta) = match visit {
            Ok(Some(v)) => v,
            Ok(None) => {
                result.modules.extend(linked_entry(&path, format, is_root));
                continue;
            }
            Err(e) => {
                complete = false;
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
        if ext.eq_ignore_ascii_case(extension(format)) {
            if !cfg!(all(target_os = "macos", target_arch = "aarch64"))
                && format == PluginFormat::Vst2
                && !meta.is_file()
            {
                continue;
            }
            let Some(module) = candidate(&path, format) else {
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
            && !(cfg!(all(target_os = "macos", target_arch = "aarch64"))
                && ext.eq_ignore_ascii_case("vst"))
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
                Err(e) => {
                    complete = false;
                    result.modules.push(PluginModule {
                        error: Some(e.to_string()),
                        ..entry(&path, format)
                    });
                }
            }
            children.sort();
            paths.extend(children.into_iter().rev().map(|p| (p, format, false)));
        }
    }
    (result, complete)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linked_support_entries_do_not_create_failed_modules() {
        for (path, format) in [
            ("VST3/SurgeXTData", PluginFormat::Vst3),
            ("CLAP/SurgeXTData", PluginFormat::Clap),
            ("VstPlugins/Presets.data", PluginFormat::Vst2),
        ] {
            assert!(linked_entry(Path::new(path), format, false).is_none());
        }
    }

    #[test]
    fn linked_roots_and_plugin_candidates_remain_unscannable_errors() {
        for (path, format, is_root) in [
            ("CustomFolder", PluginFormat::Vst3, true),
            ("Vendor/Synth.VsT3", PluginFormat::Vst3, false),
            ("Vendor/Effect.CLAP", PluginFormat::Clap, false),
            (
                if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
                    "Vendor/Legacy.VST"
                } else {
                    "Vendor/Legacy.DLL"
                },
                PluginFormat::Vst2,
                false,
            ),
        ] {
            let module = linked_entry(Path::new(path), format, is_root).unwrap();
            assert_eq!(module.path, path);
            assert_eq!(module.format, format);
            assert_eq!(
                module.error.as_deref(),
                Some("Linked paths are not scanned")
            );
            assert_eq!(module.source, PluginSource::File);
            assert!(module.fingerprint.is_none());
            assert!(module.classes.is_empty());
        }
    }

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
