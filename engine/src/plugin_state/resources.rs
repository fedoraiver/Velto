//! Immutable content addressed resources. Only the engine chooses the directory.
use sha2::{Digest, Sha256};
use std::{
    fmt, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    str::FromStr,
};
use tempfile::NamedTempFile;

const MAX_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "String", into = "String")]
pub(crate) struct Resource {
    digest: String,
    len: usize,
}

impl TryFrom<String> for Resource {
    type Error = String;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}

impl From<Resource> for String {
    fn from(value: Resource) -> Self {
        value.to_string()
    }
}

impl Resource {
    pub fn of(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_BYTES {
            return Err("A state resource cannot exceed 64 MiB.".into());
        }
        Ok(Self {
            digest: format!("{:x}", Sha256::digest(bytes)),
            len: bytes.len(),
        })
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub(crate) fn digest(&self) -> &str {
        &self.digest
    }
}

impl fmt::Display for Resource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "sha256:{}:{}", self.len, self.digest)
    }
}

impl FromStr for Resource {
    type Err = String;

    fn from_str(word: &str) -> Result<Self, String> {
        let invalid = "Expected sha256:<byte count>:<64 lowercase hex digits> (up to 64 MiB).";
        let (size, digest) = word
            .strip_prefix("sha256:")
            .and_then(|s| s.split_once(':'))
            .ok_or(invalid)?;
        let len = size.parse::<usize>().map_err(|_| invalid)?;
        if len > MAX_BYTES
            || len.to_string() != size
            || digest.len() != 64
            || !digest
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
        {
            return Err(invalid.into());
        }
        Ok(Self {
            digest: digest.into(),
            len,
        })
    }
}

#[derive(PartialEq, Eq)]
pub(crate) struct Store(PathBuf);

pub(crate) struct Prepared<'a> {
    store: &'a Store,
    key: &'a Resource,
    file: Option<NamedTempFile>,
}

pub(crate) fn linked(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    meta.is_symlink()
}

fn bad_resource() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "Invalid or corrupt state resource.",
    )
}

impl Store {
    pub fn beside(project: &Path) -> Self {
        Self(project.with_file_name(".velto-resources"))
    }

    pub(crate) fn directory(&self, create: bool) -> io::Result<&Path> {
        if create
            && let Err(e) = fs::create_dir(&self.0)
            && e.kind() != io::ErrorKind::AlreadyExists
        {
            return Err(e);
        }
        let meta = fs::symlink_metadata(&self.0)?;
        if !meta.is_dir() || linked(&meta) {
            return Err(bad_resource());
        }
        Ok(&self.0)
    }

    fn path(&self, key: &Resource) -> io::Result<PathBuf> {
        Ok(self.directory(false)?.join(format!("{}.blob", key.digest)))
    }

    pub fn read(&self, key: &Resource) -> io::Result<Vec<u8>> {
        let path = self.path(key)?;
        let meta = fs::symlink_metadata(&path)?;
        if !meta.is_file() || linked(&meta) || meta.len() != key.len as u64 {
            return Err(bad_resource());
        }
        let mut bytes = Vec::with_capacity(key.len);
        fs::File::open(path)?
            .take(key.len as u64 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() != key.len || format!("{:x}", Sha256::digest(&bytes)) != key.digest {
            return Err(bad_resource());
        }
        Ok(bytes)
    }

    /// Check both streams and sync their temporary files before publishing either.
    pub fn prepare<'a>(&'a self, key: &'a Resource, bytes: &[u8]) -> io::Result<Prepared<'a>> {
        if Resource::of(bytes).as_ref() != Ok(key) {
            return Err(bad_resource());
        }
        self.directory(true)?;
        let path = self.path(key)?;
        let file = if path.try_exists()? {
            if self.read(key)? != bytes {
                return Err(bad_resource());
            }
            None
        } else {
            let mut temp = NamedTempFile::new_in(&self.0)?;
            temp.write_all(bytes)?;
            temp.as_file().sync_all()?;
            Some(temp)
        };
        Ok(Prepared {
            store: self,
            key,
            file,
        })
    }
}

impl Prepared<'_> {
    /// Never replace an existing object, even a damaged one. Another project,
    /// template or history entry may still own it.
    pub fn publish(self) -> io::Result<()> {
        if let Some(file) = self.file {
            let path = self.store.path(self.key)?;
            if let Err(e) = file.persist_noclobber(path)
                && e.error.kind() != io::ErrorKind::AlreadyExists
            {
                return Err(e.error);
            }
            self.store.read(self.key)?;
        }
        Ok(())
    }
}
