//! Retain the verified executable for every slot through teardown. A macOS
//! loader can resolve the bundle again, so recheck the file at each boundary.
use super::Device;
use crate::plugins::{discovery, library::Library, macos};
use std::path::{Path, PathBuf};

pub(in super::super) struct Binaries<'a> {
    devices: &'a [Device],
    images: Vec<Binary>,
}

pub(super) struct Binary {
    pub(super) path: PathBuf,
    pub(super) file: discovery::Pin,
    bundle: PathBuf,
}

impl<'a> Binaries<'a> {
    pub(super) fn verify(devices: &'a [Device]) -> Result<Self, String> {
        let mut images = Vec::with_capacity(devices.len());
        for device in devices {
            let bundle = Path::new(&device.path);
            if device.format.is_audio_unit()
                && macos::registry::key(bundle) != Some((device.format, device.class_id.as_str()))
            {
                return Err("Mismatched Audio Unit registration and class".into());
            }
            if discovery::module_format(bundle)? != device.format
                || discovery::module_id(&device.path) != device.module_id
            {
                return Err("Invalid module path or format".into());
            }
            let (path, file, digest) = discovery::open_binary(bundle).map_err(|e| e.to_string())?;
            if digest != device.fingerprint {
                return Err(if device.format.is_audio_unit() {
                    "Audio Unit registration changed after approval"
                } else {
                    "Plugin binary changed after approval"
                }
                .into());
            }
            images.push(Binary {
                path,
                file,
                bundle: bundle.to_owned(),
            });
        }
        Ok(Self { devices, images })
    }

    pub(super) fn bind(self, devices: &[Device]) -> Result<Vec<Binary>, String> {
        if self.devices != devices {
            return Err("Plugin startup selection changed after verification".into());
        }
        Ok(self.images)
    }
}

impl Binary {
    pub(super) fn before_load(&self, device: &Device) -> Result<(), String> {
        self.file.check(Path::new(&device.path))
    }

    pub(super) fn verify_library(&self, _: &Library) -> Result<(), String> {
        self.file.check(&self.bundle)
    }

    pub(super) fn vst3_bundle(&self) -> Result<&Path, String> {
        macos::cf::bundle(&self.bundle, &self.path).map_err(|e| e.to_string())?;
        self.file.check(&self.bundle)?;
        Ok(&self.bundle)
    }
}
