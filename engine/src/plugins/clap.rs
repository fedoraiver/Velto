//! Only the scanner and the approved hosting child can open a module.
use super::clap_ffi::{
    CLAP_PLUGIN_FACTORY_ID, CLAP_PLUGIN_FEATURE_AUDIO_EFFECT, CLAP_PLUGIN_FEATURE_INSTRUMENT,
    CLAP_VERSION_MAJOR, clap_plugin_descriptor as Descriptor, clap_plugin_entry as Entry,
    clap_plugin_factory as Factory,
};
use super::library::Library;
use super::{MAX_CLASSES, PluginClass, PluginFormat, Scan, valid};
use std::{
    ffi::{CString, c_char, c_void},
    path::Path,
};
use velto_protocol::plugins::{PluginRole, ScanStage};

pub(super) struct Module {
    _library: Library,
    entry: Entry,
    factory: *const Factory,
}

impl Drop for Module {
    fn drop(&mut self) {
        // SAFETY: only successful initialization installs the matching callback.
        unsafe {
            (self.entry.deinit.unwrap())();
        }
    }
}

unsafe fn string(ptr: *const c_char) -> Result<String, String> {
    if ptr.is_null() {
        return Ok(String::new());
    }
    // SAFETY: descriptor strings are NUL-terminated until entry.deinit.
    unsafe {
        for len in 0..=256 {
            if *ptr.add(len) == 0 {
                return std::str::from_utf8(std::slice::from_raw_parts(ptr.cast(), len))
                    .map(str::to_owned)
                    .map_err(|_| "Invalid UTF-8 in CLAP descriptor".into());
            }
        }
    }
    Err("CLAP descriptor field exceeds 256 bytes".into())
}

unsafe fn descriptor_role(features: *const *const c_char) -> PluginRole {
    if features.is_null() {
        return PluginRole::Unknown;
    }
    let mut role = PluginRole::Unknown;
    // SAFETY: clap_plugin_descriptor.features is a null-terminated array
    // borrowed from the initialized module. Bound both the list and strings.
    for index in 0..128 {
        let ptr = unsafe { *features.add(index) };
        if ptr.is_null() {
            return role;
        }
        let next = match unsafe { string(ptr) }.as_deref() {
            Ok(s) if s.as_bytes() == CLAP_PLUGIN_FEATURE_INSTRUMENT.to_bytes() => {
                PluginRole::Instrument
            }
            Ok(s) if s.as_bytes() == CLAP_PLUGIN_FEATURE_AUDIO_EFFECT.to_bytes() => {
                PluginRole::Effect
            }
            Ok("") | Err(_) => return PluginRole::Unknown,
            _ => continue,
        };
        if role != PluginRole::Unknown && role != next {
            return PluginRole::Unknown;
        }
        role = next;
    }
    PluginRole::Unknown
}

impl Module {
    #[cfg(not(test))]
    pub(super) fn open(
        file: &Path,
        binary: &Path,
        verify: impl FnOnce(&Library) -> Result<(), String>,
    ) -> Result<Self, String> {
        Self::load(file, binary, |_| {}, verify)
    }

    pub(super) fn open_with_progress(
        file: &Path,
        binary: &Path,
        stage: fn(ScanStage),
    ) -> Result<Self, String> {
        Self::load(file, binary, stage, |_| Ok(()))
    }

    fn load(
        file: &Path,
        binary: &Path,
        stage: fn(ScanStage),
        verify: impl FnOnce(&Library) -> Result<(), String>,
    ) -> Result<Self, String> {
        let path =
            CString::new(file.to_str().ok_or("Invalid CLAP path")?).map_err(|e| e.to_string())?;
        let library = Library::open(binary)?;
        verify(&library)?;
        // SAFETY: clap_entry is a data symbol. The initialized module
        // owns its library through deinit, including on factory errors.
        unsafe {
            let symbol = library.get(c"clap_entry").ok_or("Missing clap_entry")?;
            let entry = &*symbol.cast::<Entry>();
            if entry.clap_version.major != CLAP_VERSION_MAJOR {
                return Err("Expected CLAP 1.x entry".into());
            }
            entry.deinit.ok_or("Missing CLAP deinit")?;
            stage(ScanStage::Initializing);
            if !(entry.init.ok_or("Missing CLAP init")?)(path.as_ptr()) {
                return Err("CLAP initialization failed".into());
            }
            let mut module = Self {
                _library: library,
                entry: *entry,
                factory: std::ptr::null(),
            };
            stage(ScanStage::Factory);
            module.factory = (entry.get_factory.ok_or("Missing CLAP get_factory")?)(
                CLAP_PLUGIN_FACTORY_ID.as_ptr(),
            )
            .cast();
            let factory = module.factory.as_ref().ok_or("Missing CLAP factory")?;
            if factory.get_plugin_count.is_none()
                || factory.get_plugin_descriptor.is_none()
                || factory.create_plugin.is_none()
            {
                return Err("Incomplete CLAP factory".into());
            }
            Ok(module)
        }
    }

    pub(super) fn scan(&self) -> Result<Scan, String> {
        // SAFETY: the factory and descriptor fields are borrowed only while
        // the module is initialized. Enumeration never creates an instance.
        unsafe {
            let factory = &*self.factory;
            let count = factory.get_plugin_count.unwrap()(factory);
            if count > MAX_CLASSES as u32 {
                return Err("CLAP factory exceeds 4096 descriptors".into());
            }
            let mut classes = Vec::new();
            let mut ids = std::collections::HashSet::new();
            for index in 0..count {
                let d = factory.get_plugin_descriptor.unwrap()(factory, index)
                    .as_ref()
                    .ok_or("Missing CLAP descriptor")?;
                let mut class = PluginClass {
                    role: PluginRole::Unknown,
                    plugin_id: String::new(),
                    cid: string(d.id)?,
                    name: string(d.name)?,
                    vendor: string(d.vendor)?,
                };
                if d.clap_version.major != CLAP_VERSION_MAJOR
                    || !valid(PluginFormat::Clap, &class)
                    || !ids.insert(class.cid.clone())
                {
                    return Err(format!(
                        "Invalid, duplicate or incompatible CLAP descriptor at index {index}"
                    ));
                }
                class.role = descriptor_role(d.features);
                classes.push(class);
            }
            Ok(Scan {
                classes,
                discardable: false,
            })
        }
    }
}

#[cfg(not(test))]
impl Module {
    // SAFETY: the host must outlive destroy and the module must be held by
    // the worker until every instance from this factory has been destroyed.
    pub(super) unsafe fn create(
        &self,
        id: &str,
        host: *const c_void,
    ) -> Result<*const c_void, String> {
        let id = CString::new(id).map_err(|e| e.to_string())?;
        let instance = unsafe {
            ((*self.factory).create_plugin.unwrap())(self.factory, host.cast(), id.as_ptr())
        };
        if instance.is_null() {
            return Err("CLAP factory refused the selected descriptor".into());
        }
        Ok(instance.cast())
    }
}

// SAFETY: the newly created instance owns this descriptor and its features.
pub(super) unsafe fn instance_role(descriptor: *const c_void, id: &str) -> Option<PluginRole> {
    unsafe {
        let d = descriptor.cast::<Descriptor>().as_ref()?;
        if d.clap_version.major != CLAP_VERSION_MAJOR || string(d.id).ok()? != id {
            return None;
        }
        Some(descriptor_role(d.features))
    }
}

#[test]
fn clap_instance_role_requires_the_exact_descriptor_and_supported_version() {
    use std::ptr::null;
    let features = [c"instrument".as_ptr(), null()];
    let mut descriptor = Descriptor {
        clap_version: super::clap_ffi::VERSION,
        id: c"org.example.keys".as_ptr(),
        name: null(),
        vendor: null(),
        url: null(),
        manual_url: null(),
        support_url: null(),
        version: null(),
        description: null(),
        features: features.as_ptr(),
    };
    let role = |d: &Descriptor, id| {
        // SAFETY: the descriptor and terminated feature array live throughout the call.
        unsafe { instance_role((&raw const *d).cast(), id) }
    };
    assert_eq!(
        role(&descriptor, "org.example.keys"),
        Some(PluginRole::Instrument)
    );
    assert_eq!(role(&descriptor, "org.example.Keys"), None);
    descriptor.clap_version.major = 2;
    assert_eq!(role(&descriptor, "org.example.keys"), None);
}

#[test]
fn descriptor_role_requires_an_explicit_unambiguous_audio_feature() {
    use std::ptr::null;
    let instrument = c"instrument".as_ptr();
    let effect = c"audio-effect".as_ptr();
    // SAFETY: pointers refer to static C strings and the arrays cover the
    // terminator or the full scan limit.
    unsafe {
        assert_eq!(descriptor_role(null()), PluginRole::Unknown);
        assert_eq!(
            descriptor_role([instrument, c"stereo".as_ptr(), null()].as_ptr()),
            PluginRole::Instrument
        );
        assert_eq!(
            descriptor_role([effect, null()].as_ptr()),
            PluginRole::Effect
        );
        assert_eq!(
            descriptor_role([effect, instrument, null()].as_ptr()),
            PluginRole::Unknown
        );
        assert_eq!(
            descriptor_role([c"note-effect".as_ptr(), c"synthesizer".as_ptr(), null()].as_ptr()),
            PluginRole::Unknown
        );
        assert_eq!(descriptor_role([effect; 128].as_ptr()), PluginRole::Unknown);
    }
}
