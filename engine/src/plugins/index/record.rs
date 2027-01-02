//! Store only the output of static file inspection, including rejected VST2
//! support DLLs. Native classes, diagnostics and discardable results never
//! enter this index. An explicit scan replaces only its own cache record.
use super::*;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct Record {
    pub(super) path: String,
    pub(super) format: PluginFormat,
    id: String,
    stamp: Option<files::Stamp>,
    image: Option<Image>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Image {
    fingerprint: Option<String>,
    info: Option<Vec<PluginClass>>,
    error: Option<String>,
}

pub(super) fn valid_snapshot(records: &[Record]) -> bool {
    if records.len() > 100_000 {
        return false;
    }
    let mut ids = HashSet::new();
    let mut budget = 16_384;
    let mut modules = 0;
    for record in records {
        let path = Path::new(&record.path);
        if record.path.len() > 32_768
            || !files::local(path)
            || discovery::module_format(path) != Ok(record.format)
            || discovery::module_id(&record.path) != record.id
            || !ids.insert(&record.id)
        {
            return false;
        }
        let Some(image) = &record.image else {
            if record.format != PluginFormat::Vst2 {
                return false;
            }
            continue;
        };
        modules += 1;
        let valid_pin = match &image.fingerprint {
            Some(hash) => {
                hash.len() == 64
                    && hash
                        .bytes()
                        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
            }
            None => image.error.is_some() && image.info.is_none(),
        };
        if modules > discovery::MAX_MODULES
            || image.error.as_ref().is_some_and(|e| e.len() > 4096)
            || !valid_pin
        {
            return false;
        }
        if let Some(classes) = &image.info {
            if record.format != PluginFormat::Vst3
                || image.error.is_some()
                || classes.len() > MAX_CLASSES
                || classes.len() > budget
                || classes
                    .iter()
                    .any(|c| !valid(record.format, c) || !c.plugin_id.is_empty())
            {
                return false;
            }
            budget -= classes.len();
        }
    }
    true
}

impl Record {
    pub(super) fn in_scope(&self, roots: &[Root], parents: &mut files::Pins) -> bool {
        let path = Path::new(&self.path);
        // Reject foreign paths, alternate streams and package internals before
        // making any filesystem request based on the persisted path.
        if !roots.iter().any(|(root, format)| {
            *format == self.format
                && path.starts_with(root)
                && !path
                    .ancestors()
                    .skip(1)
                    .take_while(|parent| parent.starts_with(root))
                    .any(|parent| {
                        parent.extension().is_some_and(|e| {
                            e.eq_ignore_ascii_case("clap")
                                || e.eq_ignore_ascii_case("vst3")
                                || e.eq_ignore_ascii_case(self.format.extension())
                        })
                    })
        }) {
            return false;
        }
        if parents.parents(path).is_err() {
            return false;
        }
        let Ok(meta) = discovery::checked(path) else {
            return false;
        };
        if meta.is_file() && self.image.as_ref().is_some_and(|i| i.info.is_some()) {
            return false;
        }
        path.canonicalize().is_ok_and(|p| p == path)
            && (!meta.is_dir() || discovery::package_binary(path).is_ok())
    }

    pub(super) fn inspect(path: &Path, format: PluginFormat, previous: Option<Self>) -> Self {
        let path_text = path.to_string_lossy().into_owned();
        let id = discovery::module_id(&path_text);
        let pins = files::pin_module(path);
        let before = pins.as_ref().ok().and_then(|pins| pins.stamp(path));
        if let Some(record) = previous
            && before.is_some()
            && before == record.stamp
        {
            return record;
        }
        let (image, stamp) = match pins {
            Ok(pins) => {
                let (module, complete) = discovery::inspect(path, format, None);
                let stamp =
                    before.filter(|stamp| complete && pins.stamp(path).as_ref() == Some(stamp));
                let image = module.map(|m| Image {
                    fingerprint: m.fingerprint,
                    info: (m.source == PluginSource::ModuleInfo).then_some(m.classes),
                    error: m.error,
                });
                (image, stamp)
            }
            Err(e) => (
                Some(Image {
                    fingerprint: None,
                    info: None,
                    error: Some(format!("Cannot inspect plug-in module: {e}")),
                }),
                None,
            ),
        };
        Self {
            path: path_text,
            format,
            id,
            stamp,
            image,
        }
    }

    pub(super) fn unreadable(&self) -> bool {
        // A package can have a verified binary but inaccessible moduleinfo.
        self.stamp.is_none() && self.image.as_ref().is_some_and(|i| i.error.is_some())
    }

    pub(super) fn same_image(&self, other: &Self) -> bool {
        self.stamp.is_some()
            && self.stamp == other.stamp
            && self.image.as_ref().map(|i| (&i.fingerprint, &i.error))
                == other.image.as_ref().map(|i| (&i.fingerprint, &i.error))
    }

    pub(super) fn module(&self, cache: &Cache, pins: &mut files::Pins) -> Option<PluginModule> {
        let image = self.image.as_ref()?;
        let mut module = PluginModule {
            format: self.format,
            id: self.id.clone(),
            path: self.path.clone(),
            fingerprint: image.fingerprint.clone(),
            classes: Vec::new(),
            duplicates: Vec::new(),
            source: PluginSource::File,
            error: image.error.clone(),
            scan: None,
        };
        cache.apply_with(&mut module, |path| pins.read(path));
        if let Some(info) = &image.info {
            if module.source != PluginSource::Cache {
                module.source = PluginSource::ModuleInfo;
                module.classes.clone_from(info);
            } else if module.error.is_some() {
                module.classes.clone_from(info);
            }
        }
        Some(module)
    }
}
