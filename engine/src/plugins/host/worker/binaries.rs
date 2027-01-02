//! File evidence lives for one worker launch. Only the primary image has an
//! approved digest. Package resources and adjacent DLLs have no such grant.
use super::Device;
use crate::plugins::{PluginFormat, discovery};
use std::{
    collections::HashMap,
    ffi::OsString,
    fs::File,
    io,
    os::windows::{
        ffi::OsStringExt,
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Path, PathBuf},
};
use velto_protocol::editor_timeline::{Stage, Trace};
use windows_sys::Win32::{
    Foundation::HMODULE,
    Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_ID_INFO, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TRAVERSE,
        FileIdInfo, GetFileInformationByHandleEx,
    },
    System::LibraryLoader::GetModuleFileNameW,
};

#[cfg(test)]
mod tests;

const CHANGED: &str = "Plugin binary changed after approval";

#[derive(Clone, Copy, PartialEq, Eq)]
struct Identity(u64, [u8; 16]);

fn identity(file: &File) -> Option<Identity> {
    let mut id = FILE_ID_INFO::default();
    // SAFETY: the live handle and buffer match the requested information class.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileIdInfo,
            (&raw mut id).cast(),
            size_of::<FILE_ID_INFO>() as u32,
        )
    };
    (ok != 0 && id.VolumeSerialNumber != 0 && id.FileId.Identifier != [0; 16])
        .then_some(Identity(id.VolumeSerialNumber, id.FileId.Identifier))
}

pub(in super::super) struct Binaries<'a> {
    devices: &'a [Device],
    images: Vec<Binary>,
    parents: DirectoryPins,
}

#[derive(Default)]
pub(super) struct DirectoryPins(HashMap<PathBuf, File>);

impl DirectoryPins {
    // Pin each directory just once, root first. Keep the chain in place from
    // hashing through the last path-based load, including intervening slots.
    fn pin(&mut self, binary: &Path) -> io::Result<()> {
        let parents: Vec<_> = binary
            .ancestors()
            .skip(1)
            .take_while(|p| p.file_name().is_some() && !self.0.contains_key(*p))
            .collect();
        for directory in parents.into_iter().rev() {
            let pin = File::options()
                // Attribute-only opens do not participate in share checks.
                .access_mode(FILE_READ_ATTRIBUTES | FILE_TRAVERSE)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
                .open(directory)?;
            let metadata = pin.metadata()?;
            if !metadata.is_dir() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
            {
                return Err(io::Error::other(CHANGED));
            }
            self.0.insert(directory.to_owned(), pin);
        }
        Ok(())
    }
}

pub(super) struct Binary {
    pub(super) path: PathBuf,
    // Every slot retains its own deny-write/delete handle, including hits.
    pub(super) file: File,
    id: Option<Identity>,
    format: PluginFormat,
    digest: String,
}

impl<'a> Binaries<'a> {
    pub(super) fn verify(devices: &'a [Device]) -> Result<Self, String> {
        Self::verify_with(devices, identity, discovery::fingerprint_binary)
    }

    fn verify_with(
        devices: &'a [Device],
        identify: impl Fn(&File) -> Option<Identity>,
        mut fingerprint: impl FnMut(&Path, &mut File) -> io::Result<String>,
    ) -> Result<Self, String> {
        let mut images: Vec<Binary> = Vec::with_capacity(devices.len());
        let mut parents = DirectoryPins::default();
        for (index, device) in devices.iter().enumerate() {
            let trace = Trace::current().slot(index);
            let verify = trace.span(Stage::BinaryVerify);
            let requested = Path::new(&device.path);
            if device.format.is_audio_unit()
                || !requested.is_absolute()
                || !requested
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case(device.format.extension()))
            {
                return Err("Invalid module path or format".into());
            }
            let lock = trace.span(Stage::FileLock);
            let (path, mut file) = discovery::lock_binary(requested).map_err(|e| e.to_string())?;
            parents.pin(&path).map_err(|e| e.to_string())?;
            let id = identify(&file);
            lock.finish(true);
            // At most STAGES live pins. Never share the VST2 export check with
            // another format or substitute the load path of a different copy.
            let hit = id.and_then(|key| {
                images.iter().find(|image| {
                    image.id == Some(key) && image.format == device.format && image.path == path
                })
            });
            let digest = match hit {
                Some(image) => image.digest.clone(),
                None => {
                    let hash = trace.span(Stage::Fingerprint);
                    let digest = fingerprint(&path, &mut file).map_err(|e| e.to_string())?;
                    hash.finish(true);
                    digest
                }
            };
            if digest != device.fingerprint {
                return Err(CHANGED.into());
            }
            verify.finish(true);
            images.push(Binary {
                path,
                file,
                id,
                format: device.format,
                digest,
            });
        }
        Ok(Self {
            devices,
            images,
            parents,
        })
    }

    // Consume once, after the possibly overlapping state transfer. Grant and
    // checkpoint selection remain with the caller even when every image hit.
    pub(super) fn bind(self, devices: &[Device]) -> Result<(Vec<Binary>, DirectoryPins), String> {
        if self.devices != devices {
            return Err("Plugin startup selection changed after verification".into());
        }
        Ok((self.images, self.parents))
    }
}

impl Binary {
    fn confirm(&self, requested: &Path) -> io::Result<()> {
        let (path, mut current) = discovery::lock_binary(requested)?;
        if path != self.path && path.canonicalize()? != self.path.canonicalize()? {
            return Err(io::Error::other(CHANGED));
        }
        let same = match (identity(&self.file), identity(&current)) {
            (Some(original), Some(now)) => original == now,
            _ => discovery::fingerprint_binary(&path, &mut current)? == self.digest,
        };
        same.then_some(()).ok_or_else(|| io::Error::other(CHANGED))
    }

    // Resolve the approved package again after the state transfer.
    pub(super) fn before_load(&self, device: &Device) -> Result<(), String> {
        self.confirm(Path::new(&device.path))
            .map_err(|e| e.to_string())
    }

    // Query the actual loader reference while its owner and the pins are live.
    #[cfg(not(test))]
    pub(super) fn verify_library(
        &self,
        library: &crate::plugins::library::Library,
    ) -> Result<(), String> {
        self.loaded(library.handle())
    }

    pub(super) fn loaded(&self, module: HMODULE) -> Result<(), String> {
        if module.is_null() {
            return Err("Missing plugin module handle".into());
        }
        let mut name = vec![0u16; 32768];
        // SAFETY: the caller retains the HMODULE and the count is in UTF-16 units.
        let len = unsafe { GetModuleFileNameW(module, name.as_mut_ptr(), name.len() as u32) };
        if len == 0 || len as usize >= name.len() {
            return Err("Cannot identify the loaded plugin module".into());
        }
        let path = PathBuf::from(OsString::from_wide(&name[..len as usize]));
        if !path.is_absolute() {
            return Err(CHANGED.into());
        }
        self.confirm(&path).map_err(|e| e.to_string())
    }

    // The VST3 SDK owns its HINSTANCE. Acquire a separate reference by the
    // exact absolute DLL path passed to Module::create, never by basename.
    #[cfg(not(test))]
    pub(super) fn loaded_vst3(&self) -> Result<(), String> {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::{
            Foundation::FreeLibrary, System::LibraryLoader::GetModuleHandleExW,
        };

        let name: Vec<_> = self.path.as_os_str().encode_wide().chain([0]).collect();
        let mut module = std::ptr::null_mut();
        // SAFETY: the path is terminated and a successful call adds one reference.
        if unsafe { GetModuleHandleExW(0, name.as_ptr(), &mut module) } == 0 {
            return Err("Cannot identify the loaded VST3 module".into());
        }
        let result = self.loaded(module);
        // SAFETY: release only the reference acquired above.
        unsafe { FreeLibrary(module) };
        result
    }
}
