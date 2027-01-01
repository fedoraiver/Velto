//! A receipt means only that Velto staged this physical member for this
//! checkout. It cannot authorize reading it into a draft or deleting it.
//! Keep receipts outside both the package inventory and the v1 owner lease.
use super::*;
use sha2::{Digest, Sha256};
use std::{fs::File, io::Read};

fn invalid() -> io::Error {
    io::Error::other("Unverified package installation receipt.")
}

fn private(file: &File) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    velto_local::user_data::verify_private(file)?;
    #[cfg(not(target_os = "macos"))]
    let _ = file;
    Ok(())
}

fn bind(hash: &mut Sha256, file: &File) -> io::Result<()> {
    let (volume, index) = storage::identity(file)?;
    hash.update(volume.to_le_bytes());
    hash.update(index.to_le_bytes());
    Ok(())
}

struct Journal {
    path: PathBuf,
    directory: File,
    scope: Sha256,
}

impl Journal {
    fn open(root: &Path, create: bool) -> io::Result<Self> {
        let home = root.parent().ok_or_else(invalid)?;
        let parent = home.parent().ok_or_else(invalid)?;
        let mut scope = Sha256::new_with_prefix(b"Velto.Install.v1");
        for handle in [
            storage::directory(home)?,
            storage::directory(root)?,
            storage::regular(&home.join("owner"))?,
        ] {
            private(&handle)?;
            bind(&mut scope, &handle)?;
        }
        scope.update(home.as_os_str().as_encoded_bytes());
        let path = parent.join(format!(
            ".velto-install-{:x}.veltopack.workspace",
            scope.clone().finalize()
        ));
        if create
            && let Err(e) = storage::create_private_dir(&path)
            && e.kind() != ErrorKind::AlreadyExists
        {
            return Err(e);
        }
        let directory = storage::directory(&path)?;
        private(&directory)?;
        bind(&mut scope, &directory)?;
        Ok(Self {
            path,
            directory,
            scope,
        })
    }

    fn key(&self, path: &Path, member: storage::Id, hash: &[u8; 32]) -> String {
        // File IDs survive a same-volume rename, including Windows creation
        // time tunneling. A same-byte replacement gets a different receipt.
        let mut digest = self.scope.clone();
        digest.update(member.0.to_le_bytes());
        digest.update(member.1.to_le_bytes());
        digest.update(hash);
        for part in path.components() {
            digest.update([0]);
            digest.update(part.as_os_str().as_encoded_bytes());
        }
        format!("{:x}", digest.finalize())
    }

    fn stamp(&self, name: &str, file: &File) -> io::Result<[u8; 32]> {
        let mut digest = self.scope.clone();
        bind(&mut digest, file)?;
        digest.update(name);
        Ok(digest.finalize().into())
    }

    fn verify(&self) -> io::Result<()> {
        private(&self.directory)?;
        storage::verify_directory(&self.path, &self.directory)
    }

    fn read(&self, name: &str) -> io::Result<Version> {
        self.verify()?;
        let path = self.path.join(name);
        let mut file = storage::regular(&path)?;
        private(&file)?;
        let stamp = self.stamp(name, &file)?;
        let mut bytes = [0; 32];
        file.read_exact(&mut bytes)?;
        if file.metadata()?.len() != 32 || stamp != bytes {
            return Err(invalid());
        }
        self.verify()?;
        Version::published(file, Sha256::digest(stamp).into())
    }
}

pub(super) struct Proof {
    journal: Journal,
    path: PathBuf,
    receipt: Version,
}

impl Proof {
    pub(super) fn check(
        root: &Path,
        path: &Path,
        member: &Version,
        hash: &[u8; 32],
    ) -> io::Result<Self> {
        // No receipt may turn an ordinary loose file into an installation.
        let key = path.strip_prefix(root).map_err(|_| invalid())?;
        let name = key
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(invalid)?;
        let recognized = if key.parent() == Some(Path::new("Media")) {
            package::freeze_path(&format!("Media/{name}"))
        } else if key.parent() == Some(Path::new(".velto-resources")) {
            name == format!("{:x}.blob", sha2::digest::Output::<Sha256>::from(*hash))
                || name
                    .strip_prefix("pool-")
                    .and_then(|s| s.strip_suffix(".json"))
                    .is_some_and(|id| {
                        id.len() == 64 && id.bytes().all(|b| matches!(b,b'0'..=b'9' | b'a'..=b'f'))
                    })
        } else {
            false
        };
        if !recognized {
            return Err(invalid());
        }
        let journal = Journal::open(root, false)?;
        let key = journal.key(path, member.id, hash);
        let receipt = journal.read(&key)?;
        Ok(Self {
            path: journal.path.join(key),
            journal,
            receipt,
        })
    }

    pub(super) fn verify(&self) -> Result<(), String> {
        self.journal.verify().map_err(|e| e.to_string())?;
        private(&storage::regular(&self.path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        self.receipt.verify(&self.path)
    }
}

/// Publish evidence before the member rename. Interruption on the other
/// side of the rename can then be distinguished from an unrelated loose file.
pub(super) fn record(
    root: &Path,
    path: &Path,
    file: &NamedTempFile,
    hash: &[u8; 32],
) -> io::Result<()> {
    let journal = Journal::open(root, true)?;
    let key = journal.key(path, storage::identity(file.as_file())?, hash);
    let mut temp = NamedTempFile::new_in(file.path().parent().unwrap())?;
    let stamp = journal.stamp(&key, temp.as_file())?;
    temp.write_all(&stamp)?;
    temp.as_file().sync_all()?;
    journal.verify()?;
    if let Err(failed) = temp.persist_noclobber(journal.path.join(&key))
        && failed.error.kind() != ErrorKind::AlreadyExists
    {
        return Err(failed.error);
    }
    journal.read(&key)?;
    #[cfg(unix)]
    {
        journal.directory.sync_all()?;
        storage::directory(journal.path.parent().unwrap())?.sync_all()?;
    }
    Ok(())
}

// Only a clean checkout can retire its receipts. Never enumerate or remove
// members based on receipt contents, and never recursively remove a journal.
pub(super) fn cleanup(root: &Path) -> io::Result<()> {
    let journal = Journal::open(root, false)?;
    let mut retired = false;
    for item in fs::read_dir(&journal.path)?.take(16_384) {
        let item = item?;
        let name = item.file_name().into_string().map_err(|_| invalid())?;
        if name.len() != 64 || !name.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        if let Ok(receipt) = journal.read(&name) {
            journal.verify()?;
            receipt.verify(&item.path()).map_err(io::Error::other)?;
            fs::remove_file(item.path())?;
            retired = true;
        }
    }
    if !retired {
        return Ok(());
    }
    journal.verify()?;
    drop(journal.directory);
    fs::remove_dir(journal.path)
}
