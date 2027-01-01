//! Bound the legacy tree before running the package inventory. Even a link
//! listed in a valid descriptor is forbidden in the recovery tree.
use super::*;
use sha2::{Digest, Sha256};
use std::io::Read;

const MIB: u64 = 1024 * 1024;
const RESOURCES: &str = ".velto-resources";

fn invalid() -> io::Error {
    io::Error::other("Unexpected or changed package recovery entry.")
}

struct Entry {
    version: Version,
    hash: [u8; 32],
    size: u64,
}

fn entry(path: &Path, limit: u64) -> io::Result<Entry> {
    let file = storage::regular(path)?;
    let size = file.metadata()?.len();
    let mut hash = Sha256::new();
    if size > limit || io::copy(&mut (&file).take(size + 1), &mut hash)? != size {
        return Err(invalid());
    }
    let hash = hash.finalize().into();
    Ok(Entry {
        version: Version::published(file, hash)?,
        hash,
        size,
    })
}

pub(super) fn owner(home: &Path) -> io::Result<Version> {
    Ok(entry(&home.join("owner"), 256)?.version)
}

fn read_checked(path: &Path, limit: u64, expected: &[u8; 32]) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    storage::regular(path)
        .map_err(error)?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(error)?;
    if bytes.len() as u64 > limit || Sha256::digest(&bytes)[..] != *expected {
        return Err(invalid().to_string());
    }
    Ok(bytes)
}

pub(super) struct Snapshot {
    dirs: BTreeMap<PathBuf, File>,
    files: BTreeMap<PathBuf, Entry>,
    proofs: Vec<install::Proof>,
}

// The package writer checks the exact member names, project references,
// hashes and combined quotas. These bounds also apply to invalid projects.
fn limit(key: &Path) -> io::Result<u64> {
    if key == Path::new(PROJECT) {
        return Ok(4 * MIB);
    }
    if key == Path::new(package::LINKS) {
        return Ok(package::MAX_LINKS);
    }
    let extension = key
        .extension()
        .and_then(|s| s.to_str())
        .ok_or_else(invalid)?;
    if key.starts_with("Media")
        && ["wav", "aif", "aiff"]
            .iter()
            .any(|s| extension.eq_ignore_ascii_case(s))
    {
        return Ok(crate::media::access::MAX_BYTES);
    }
    if key.starts_with(RESOURCES) && matches!(extension, "json" | "blob") {
        return Ok(64 * MIB);
    }
    Err(invalid())
}

impl Snapshot {
    pub(super) fn capture(root: &Path) -> Result<Self, String> {
        let mut snapshot = Self {
            dirs: BTreeMap::new(),
            files: BTreeMap::new(),
            proofs: Vec::new(),
        };
        let mut remaining = 2 * 1024 * MIB;
        snapshot.scan(root, &mut remaining).map_err(error)?;
        Ok(snapshot)
    }

    fn scan(&mut self, dir: &Path, remaining: &mut u64) -> io::Result<()> {
        for item in fs::read_dir(dir)? {
            let item = item?;
            let name = PathBuf::from(item.file_name());
            if name == Path::new("Media") || name == Path::new(RESOURCES) {
                let subdir = storage::directory(&item.path())?;
                for child in fs::read_dir(item.path())? {
                    let child = child?;
                    self.insert(name.join(child.file_name()), &child.path(), remaining)?;
                }
                storage::verify_directory(&item.path(), &subdir)?;
                self.dirs.insert(name, subdir);
            } else {
                self.insert(name, &item.path(), remaining)?;
            }
        }
        Ok(())
    }

    fn insert(&mut self, key: PathBuf, path: &Path, remaining: &mut u64) -> io::Result<()> {
        if self.files.len() >= 16_384 {
            return Err(invalid());
        }
        let file = entry(path, limit(&key)?.min(*remaining))?;
        *remaining -= file.size;
        self.files.insert(key, file);
        Ok(())
    }

    pub(super) fn verify(&self, root: &Path) -> Result<(), String> {
        for proof in &self.proofs {
            proof.verify()?;
        }
        for (key, dir) in &self.dirs {
            storage::verify_directory(&root.join(key), dir).map_err(error)?;
        }
        // Count directories as well. An empty directory is invisible to the
        // package index, but creating one still invalidates a recovery ticket.
        let mut seen = 0;
        for dir in std::iter::once(Path::new("")).chain(self.dirs.keys().map(PathBuf::as_path)) {
            for item in fs::read_dir(root.join(dir)).map_err(error)? {
                let item = item.map_err(error)?;
                let key = dir.join(item.file_name());
                if let Some(pin) = self.dirs.get(&key) {
                    storage::verify_directory(&item.path(), pin).map_err(error)?;
                } else {
                    let file = self.files.get(&key).ok_or_else(|| invalid().to_string())?;
                    file.version.verify(&item.path())?;
                }
                seen += 1;
            }
        }
        if seen != self.files.len() + self.dirs.len() {
            return Err(invalid().to_string());
        }
        Ok(())
    }

    pub(super) fn bytes(&self, root: &Path, key: &Path) -> Result<Vec<u8>, String> {
        let entry = self.files.get(key).ok_or_else(|| invalid().to_string())?;
        read_checked(&root.join(key), entry.size, &entry.hash)
    }

    pub(super) fn source(&self, root: &Path) -> Result<String, String> {
        let mut source = String::from_utf8(self.bytes(root, Path::new(PROJECT))?)
            .map_err(|_| "Invalid UTF-8 recovery text.")?;
        if source.starts_with('\u{feff}') {
            source.remove(0);
        }
        if source.contains('\0') {
            return Err("Invalid recovery text.".into());
        }
        Ok(source)
    }

    /// Only an interrupted installation may open the saved version directly.
    /// An ordinary dirty checkout still needs explicit managed recovery.
    pub(super) fn interrupted(&self) -> bool {
        !self.proofs.is_empty()
    }

    pub(super) fn changes(
        &mut self,
        root: &Path,
        saved: &Workspace,
        direct: bool,
    ) -> Result<Option<Vec<PathBuf>>, String> {
        let base = &saved.baseline;
        let mut temp = tempfile::tempfile_in(saved.package.parent().unwrap()).map_err(error)?;
        let checked = package::write_indexed(root, &mut temp, saved.mode()).ok();
        // A partially installed delta cannot be a draft. Check every extra
        // file, even after finding the first receipt. An unrelated orphan
        // must still block the entire recovery, without removing anything.
        for (key, file) in &self.files {
            if !base.contains_key(key)
                && checked.as_ref().and_then(|index| index.get(key)) != Some(&file.hash)
            {
                self.proofs.push(
                    install::Proof::check(root, &root.join(key), &file.version, &file.hash)
                        .map_err(error)?,
                );
            }
        }
        if self.interrupted() {
            return Ok(None);
        }
        // A switched manifest can already select new media before the text
        // changes. During first save it can also leave the old owner beside
        // the new one. Direct open has no draft prompt, so require evidence
        // for every differing resource before isolating either state.
        if direct {
            let project = Path::new(PROJECT);
            let old_pool = crate::resource_pool::PackagePool::path(None);
            let dual = base.contains_key(&old_pool)
                && self.files.contains_key(&old_pool)
                && checked
                    .as_ref()
                    .is_some_and(|index| !index.contains_key(&old_pool));
            let same_text = self.files.get(project).map(|entry| &entry.hash) == base.get(project);
            if (same_text || dual || checked.is_none())
                && base.keys().all(|key| self.files.contains_key(key))
            {
                for (key, file) in &self.files {
                    if key != project && base.get(key) != Some(&file.hash) {
                        self.proofs.push(
                            install::Proof::check(root, &root.join(key), &file.version, &file.hash)
                                .map_err(error)?,
                        );
                    }
                }
            }
            return Ok(None);
        }
        let Some(index) = checked else {
            return Ok(None);
        };
        if index == *base {
            return Err("No verified change to the saved workspace.".into());
        }
        // A draft overlay cannot express deletions. Never forward an altered
        // link descriptor, even when the replacement looks well-formed.
        if index.len() != self.files.len()
            || self
                .files
                .iter()
                .any(|(key, file)| index.get(key) != Some(&file.hash))
            || base.keys().any(|key| !index.contains_key(key))
            || index.get(Path::new(package::LINKS)) != base.get(Path::new(package::LINKS))
        {
            return Ok(None);
        }
        saved.lease().verify().map_err(error)?;
        let saved_source = read_checked(saved.project(), 4 * MIB, &base[Path::new(PROJECT)])?;
        let saved_project = crate::format::parse(
            std::str::from_utf8(&saved_source).map_err(|_| "Invalid saved project text.")?,
        )?;
        let Some(project) = self
            .source(root)
            .ok()
            .and_then(|text| crate::format::parse(&text).ok())
        else {
            return Ok(None);
        };
        if !saved_project.id_persisted || !project.id_persisted || saved_project.id != project.id {
            return Ok(None);
        }
        let changes = index
            .into_iter()
            .filter(|(path, hash)| path != Path::new(PROJECT) && base.get(path) != Some(hash))
            .map(|(path, _)| path)
            .collect();
        Ok(Some(changes))
    }
}
