//! AudioComponent.h describes registrations, not executable paths. Only the
//! authorized probe may validate and only the worker may instantiate them.
use super::{cf, *};
use std::{ffi::c_void, ptr::null_mut};
use velto_protocol::plugins::{PluginRole, ScanStage};

pub(in super::super) type Component = *mut c_void;
pub(in super::super) const INSTRUMENT: u32 = u32::from_be_bytes(*b"aumu");
pub(in super::super) const MUSIC_EFFECT: u32 = u32::from_be_bytes(*b"aumf");
const EFFECT: u32 = u32::from_be_bytes(*b"aufx");
const TYPES: [u32; 3] = [INSTRUMENT, EFFECT, MUSIC_EFFECT];
const V3: u32 = 4;
const HIDDEN: u32 = 1;
const CHANGED: &str = "Audio Unit registration changed or is ambiguous. Discover again.";

#[repr(C)]
#[derive(Default, Copy, Clone)]
struct Description {
    kind: u32,
    subtype: u32,
    manufacturer: u32,
    flags: u32,
    mask: u32,
}
const _: () = assert!(size_of::<Description>() == 20);

#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {
    fn AudioComponentFindNext(prev: Component, query: *const Description) -> Component;
    fn AudioComponentGetDescription(component: Component, desc: *mut Description) -> i32;
    fn AudioComponentGetVersion(component: Component, version: *mut u32) -> i32;
    fn AudioComponentCopyName(component: Component, name: *mut *const c_void) -> i32;
    fn AudioComponentValidate(
        component: Component,
        options: *const c_void,
        result: *mut u32,
    ) -> i32;
}

pub(in super::super) struct Registration {
    pub(in super::super) component: Component,
    pub(in super::super) format: PluginFormat,
    pub(in super::super) version: u32,
    desc: Description,
    name: String,
}

impl Registration {
    pub(in super::super) fn needs_async(&self) -> bool {
        self.format == PluginFormat::Auv3 || self.desc.flags & 8 != 0
    }

    pub(in super::super) fn codes(&self) -> [u32; 3] {
        [self.desc.kind, self.desc.subtype, self.desc.manufacturer]
    }

    pub(in super::super) fn cid(&self) -> String {
        let [a, b, c] = self.codes();
        format!("{a:08X}{b:08X}{c:08X}")
    }

    fn path(&self) -> String {
        format!("/AudioComponents/{}/{}", self.format.key(), self.cid())
    }

    pub(super) fn fingerprint(&self) -> String {
        let mut hash = Sha256::new();
        hash.update(b"Velto AudioComponent v1\0");
        hash.update(self.format.key());
        for value in self
            .codes()
            .into_iter()
            .chain([self.desc.flags, self.version])
        {
            hash.update(value.to_be_bytes());
        }
        hash.update(self.name.as_bytes());
        format!("{:x}", hash.finalize())
    }

    fn class(&self) -> PluginClass {
        let (vendor, name) = self
            .name
            .split_once(':')
            .filter(|(_, n)| !n.trim().is_empty())
            .unwrap_or(("", &self.name));
        PluginClass {
            plugin_id: String::new(),
            cid: self.cid(),
            name: name.trim().into(),
            vendor: vendor.trim().into(),
            role: if self.desc.kind == INSTRUMENT {
                PluginRole::Instrument
            } else {
                PluginRole::Effect
            },
        }
    }

    fn read(component: Component) -> Option<Self> {
        let mut desc = Description::default();
        let mut version = 0;
        let mut name = std::ptr::null();
        // SAFETY: the registry supplied the component. CopyName transfers one reference.
        unsafe {
            if AudioComponentGetDescription(component, &mut desc) != 0
                || !TYPES.contains(&desc.kind)
                || desc.flags & HIDDEN != 0
                || desc.subtype == 0
                || desc.manufacturer == 0
                || AudioComponentGetVersion(component, &mut version) != 0
                || AudioComponentCopyName(component, &mut name) != 0
            {
                return None;
            }
            let name = cf::Owned::new(name).ok()?;
            let name = cf::text(name.as_ptr(), 256).filter(|n| !n.trim().is_empty())?;
            let format = if desc.flags & V3 != 0 {
                PluginFormat::Auv3
            } else {
                PluginFormat::Auv2
            };
            Some(Self {
                component,
                format,
                version,
                desc,
                name,
            })
        }
    }
}

pub(in super::super) fn key(path: &Path) -> Option<(PluginFormat, &str)> {
    let (version, cid) = path
        .to_str()?
        .strip_prefix("/AudioComponents/")?
        .split_once('/')?;
    let format = PluginFormat::from_key(version)?;
    (format.is_audio_unit()
        && format.valid_id(cid)
        && !cid.bytes().any(|b| b.is_ascii_lowercase())
        && TYPES.contains(&u32::from_str_radix(cid.get(..8)?, 16).ok()?))
    .then_some((format, cid))
}

fn visit(query: Description, mut take: impl FnMut(Component)) -> Result<(), String> {
    let mut previous = null_mut();
    for _ in 0..=discovery::MAX_MODULES {
        // SAFETY: FindNext only enumerates metadata. No factory is opened.
        let next = unsafe { AudioComponentFindNext(previous, &query) };
        if next.is_null() {
            return Ok(());
        }
        if previous == next {
            return Err(CHANGED.into());
        }
        take(next);
        previous = next;
    }
    Err("Audio Unit registration limit reached".into())
}

pub(super) fn lookup(path: &Path) -> Result<Registration, String> {
    let (format, cid) = key(path).ok_or(CHANGED)?;
    let code = |i| u32::from_str_radix(&cid[i..i + 8], 16).unwrap();
    let query = Description {
        kind: code(0),
        subtype: code(8),
        manufacturer: code(16),
        flags: if format == PluginFormat::Auv3 { V3 } else { 0 },
        mask: V3,
    };
    let mut found = None;
    let mut count = 0;
    visit(query, |component| {
        count += 1;
        if count == 1 {
            found = Registration::read(component);
        }
    })?;
    found
        .filter(|r| count == 1 && r.format == format && r.cid() == cid)
        .ok_or_else(|| CHANGED.into())
}

pub(in super::super) fn resolve(path: &Path, hash: &str) -> Result<Registration, String> {
    let row = lookup(path)?;
    if row.fingerprint() != hash {
        return Err(CHANGED.into());
    }
    Ok(row)
}

fn module(row: &Registration) -> PluginModule {
    let path = row.path();
    PluginModule {
        format: row.format,
        id: discovery::module_id(&path),
        path,
        fingerprint: Some(row.fingerprint()),
        source: PluginSource::ModuleInfo,
        classes: vec![row.class()],
        duplicates: vec![],
        error: None,
        scan: None,
    }
}

#[cfg(not(test))]
pub(in super::super) fn discover(catalog: &mut PluginCatalog, cache: &Cache) {
    let mut rows = std::collections::BTreeMap::new();
    for kind in TYPES {
        let query = Description {
            kind,
            ..Default::default()
        };
        if let Err(error) = visit(query, |component| {
            if let Some(row) = Registration::read(component) {
                rows.entry(row.path())
                    .and_modify(|r| *r = None)
                    .or_insert(Some(row));
            }
        }) {
            catalog.error = Some(error);
            return;
        }
    }
    let classes: usize = catalog.modules.iter().map(|m| m.classes.len()).sum();
    for (added, row) in rows.into_values().flatten().enumerate() {
        if catalog.modules.len() >= discovery::MAX_MODULES || classes + added >= 16_384 {
            catalog.error = Some("Plug-in catalog limit reached".into());
            return;
        }
        let mut module = module(&row);
        cache.apply(&mut module);
        catalog.modules.push(module);
    }
}

pub(in super::super) fn scan(path: &Path, hash: &str) -> Result<Scan, String> {
    let row = resolve(path, hash)?;
    probe::stage(ScanStage::CheckingLayout);
    let mut result = 0;
    // SAFETY: only the single-module probe reaches this potentially executing call.
    let status = unsafe { AudioComponentValidate(row.component, std::ptr::null(), &mut result) };
    if status != 0 || result != 1 {
        return Err(format!(
            "Audio Unit validation failed (OSStatus {status}, result {result})"
        ));
    }
    if resolve(path, hash)?.component != row.component {
        return Err(CHANGED.into());
    }
    Ok(Scan {
        classes: vec![row.class()],
        discardable: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row() -> Registration {
        Registration {
            component: null_mut(),
            format: PluginFormat::Auv2,
            version: 1,
            desc: Description {
                kind: INSTRUMENT,
                subtype: 0x61624364,
                manufacturer: 0x76656E64,
                ..Default::default()
            },
            name: "Example: Keys".into(),
        }
    }

    #[test]
    fn registry_paths_are_exact_and_never_bundle_paths() {
        let r = row();
        assert_eq!(r.cid(), "61756D756162436476656E64");
        assert_eq!(
            key(Path::new(&r.path())),
            Some((PluginFormat::Auv2, r.cid().as_str()))
        );
        for bad in [
            r.path().to_lowercase(),
            r.path().replace("auv2", "vst3"),
            r.path().replace("61756D75", "61756F75"),
            r.path().replace("76656E64", "00000000"),
            format!("{}/", r.path()),
            format!("/tmp/{}.component", r.cid()),
        ] {
            assert!(key(Path::new(&bad)).is_none());
        }
    }

    #[test]
    fn registry_identity_separates_generations_and_metadata_changes() {
        let mut r = row();
        let original = module(&r);
        assert_eq!(r.class().vendor, "Example");
        assert_eq!(r.class().role, PluginRole::Instrument);
        r.version += 1;
        assert_ne!(r.fingerprint(), original.fingerprint.clone().unwrap());
        r.version -= 1;
        r.name.push('!');
        assert_ne!(r.fingerprint(), original.fingerprint.clone().unwrap());
        r.name.pop();
        r.format = PluginFormat::Auv3;
        assert_ne!(module(&r).id, original.id);
        assert_ne!(module(&r).fingerprint, original.fingerprint);
        assert_eq!(
            discovery::module_format(Path::new(&r.path())),
            Ok(PluginFormat::Auv3)
        );
        r.desc.kind = EFFECT;
        assert_eq!(r.class().role, PluginRole::Effect);
    }

    #[test]
    fn audio_unit_prompts_explain_registration_and_execution_without_ui() {
        let mut m = module(&row());
        for lang in [Lang::En, Lang::Zh] {
            let discovery = super::super::prompt(lang, None).unwrap();
            assert!(discovery.contains("AUv2") && discovery.contains("AUv3"));
            let scan = super::super::prompt(lang, Some(&m)).unwrap();
            assert!(scan.contains("Example") && scan.contains("Keys") && scan.contains(&m.path));
            assert!(scan.contains(m.fingerprint.as_ref().unwrap()));
            assert!(scan.contains("SHA-256") && scan.contains("macOS"));
            assert_eq!(
                scan.chars()
                    .any(|c| (0x4e00..=0x9fff).contains(&(c as u32))),
                lang == Lang::Zh
            );
            assert_eq!(scan.contains("runs plug-in code"), lang == Lang::En);
            assert_eq!(
                scan.contains("registration metadata only"),
                lang == Lang::En
            );
            assert_eq!(scan.contains("not a file path"), lang == Lang::En);
        }
        m.format = PluginFormat::Auv3;
        assert!(super::super::prompt(Lang::En, Some(&m)).is_none());
        m.fingerprint = None;
        assert!(super::super::prompt(Lang::Zh, Some(&m)).is_none());
    }

    #[test]
    fn validation_must_match_the_single_discovered_class() {
        let r = row();
        let mut m = module(&r);
        let report = |classes| {
            Report::from(Ok(Scan {
                classes,
                discardable: false,
            }))
        };
        assert!(matches_registration(&m, &report(vec![r.class()])));
        assert!(!matches_registration(
            &m,
            &report(vec![r.class(), r.class()])
        ));
        let mut different = r.class();
        different.role = PluginRole::Effect;
        assert!(!matches_registration(&m, &report(vec![different])));
        install(&mut m, Err("Denied".into()).into(), PluginSource::Factory);
        assert!(m.error.is_some() && m.classes.len() == 1);
        assert!(matches_registration(&m, &report(vec![r.class()])));
    }
}
