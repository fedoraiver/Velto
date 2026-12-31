//! Replay only one draft's retained versions over a verified shared package.
//! The caller merges the text and checks permissions before publication.
use super::*;
use std::path::PathBuf;

type Entries = BTreeMap<String, Entry>;
type Members = BTreeMap<PathBuf, Vec<u8>>;

impl Pool<'_> {
    /// Note and curve edits automatically retain their preimages. The reviewer
    /// can reconstruct the published versions from text without receiving
    /// any of the author's intermediate versions or files.
    pub(crate) fn text_history_only(&self, base: Option<&[u8]>, delta: &Members) -> bool {
        if delta.is_empty() {
            return true;
        }
        let before = match base {
            None => Entries::new(),
            Some(bytes) => match self.archive.decode_base(bytes) {
                Ok((_, entries)) => entries,
                Err(_) => return false,
            },
        };
        let current = &self.archive.entries;
        if before.keys().any(|id| !current.contains_key(id)) {
            return false;
        }
        let mut members =
            BTreeSet::from([PathBuf::from(".velto-resources").join(self.archive.name())]);
        for (id, entry) in current {
            let old = before.get(id);
            if old == Some(entry) {
                continue;
            }
            if entry.protected != old.is_some_and(|e| e.protected)
                || entry.recording_version.is_some()
                || old.is_some_and(|e| e.versions.iter().any(|v| !entry.versions.contains(v)))
            {
                return false;
            }
            for version in &entry.versions {
                match version {
                    Content::Pattern { block, .. } | Content::CurveSource { block } => {
                        members.insert(blob_path(block));
                    }
                    _ => return false,
                }
            }
        }
        delta.keys().all(|key| members.contains(key))
    }
}

fn blob_path(key: &Resource) -> PathBuf {
    let hash = key.digest();
    format!(".velto-resources/{hash}.blob").into()
}

// Live patterns and curves need no blob until they are retained. Plugin
// declarations, on the other hand, always depend on stored bytes.
fn dependencies(entries: &Entries, states: &Index, live: &Definitions<'_>) -> BTreeSet<Resource> {
    entries
        .values()
        .flat_map(|entry| &entry.versions)
        .flat_map(Content::dependencies)
        .chain(plugin_state::referenced_resources(states))
        .chain(archive_keys(live))
        .cloned()
        .collect()
}

fn merge_entries(
    base: &Entries,
    draft: Entries,
    shared: &mut Entries,
    after: &Definitions<'_>,
) -> Result<(), String> {
    if base.keys().any(|id| !draft.contains_key(id)) {
        return Err("Cannot replay a resource purge over shared changes.".into());
    }
    for (id, incoming) in draft {
        let before = base.get(&id);
        let existing = shared.get(&id);
        if before == Some(&incoming) || existing == Some(&incoming) {
            continue;
        }
        if before.is_some() && existing.is_none() {
            return Err(format!("The shared resource {id} was removed."));
        }
        let protected = before.is_some_and(|e| e.protected);
        if (protected && !incoming.protected) || existing.is_some_and(|e| e.protected != protected)
        {
            return Err(format!("Conflicting protection for resource {id}."));
        }
        // Only a take publication can create this marker. Replaying edits to
        // a retained media path must never move or erase the shared marker.
        let recording = before.and_then(|e| e.recording_version.as_ref());
        if incoming.recording_version.as_ref() != recording
            || (recording.is_some()
                && existing.and_then(|e| e.recording_version.as_ref()) != recording)
        {
            return Err(format!("Conflicting recording version for resource {id}."));
        }
        let target = shared.entry(id.clone()).or_default();
        let mut retained: BTreeSet<_> = target.versions.iter().map(Content::version).collect();
        let additions: BTreeSet<_> = incoming.versions.iter().map(Content::version).collect();
        if additions.len() != incoming.versions.len()
            || before.is_some_and(|entry| {
                entry.versions.iter().any(|v| {
                    let key = v.version();
                    !retained.contains(&key) || !additions.contains(&key)
                })
            })
        {
            return Err(format!("Missing or duplicate versions for resource {id}."));
        }

        // With no live declaration the last retained version determines reuse.
        // Two different selections need an explicit resolution in that case.
        // With no original index, both branches can have archived the same
        // live preimage for the first time.
        let prior = before.map(Entry::head).or_else(|| {
            target
                .versions
                .first()
                .filter(|v| Some(*v) == incoming.versions.first())
        });
        let selected = match (after.get(&id), target.versions.last()) {
            (Some(live), _) => &live.content,
            (None, Some(head)) if Some(head) != prior && head != incoming.head() => {
                if Some(incoming.head()) != prior {
                    return Err(format!("Conflicting retained versions for resource {id}."));
                }
                head
            }
            _ => incoming.head(),
        }
        .clone();
        target.protected |= incoming.protected;
        for version in incoming.versions {
            if retained.insert(version.version()) {
                target.versions.push(version);
            }
        }
        // Unchanged live blocks may exist only in the project text.
        if retained.contains(&selected.version()) {
            target.select(&selected);
        }
    }
    Ok(())
}

/// Return only new or changed package members. Never stage files in the
/// shared workspace, follow links, or read a path supplied by a draft.
pub(crate) fn rebase_entries(
    base_manifest: Option<&[u8]>,
    draft: &Members,
    shared_path: &Path,
    shared_text: &str,
    candidate: &str,
    project_id: &str,
) -> Result<Members, String> {
    let (previous, states) = format::parse_document(shared_text, project_id)?;
    let (next, next_states) = format::parse_document(candidate, project_id)?;
    if previous.id != project_id
        || next.id != project_id
        || (previous.id_persisted && !next.id_persisted)
    {
        return Err("Cannot rebase resources across project identities.".into());
    }
    let mut pool =
        Pool::open(shared_path, &previous, shared_text, &states).map_err(|e| e.to_string())?;
    let name = PathBuf::from(format!(".velto-resources/{}", pool.archive.name()));
    let after = definitions(
        shared_path,
        &next,
        candidate,
        &next_states,
        pool.archive.portable,
        Some(draft),
    )
    .map_err(|e| e.to_string())?;
    let known = dependencies(&pool.archive.entries, &states, &pool.current);
    let media: BTreeSet<_> = pool.media_paths().map(str::to_owned).collect();
    let base = base_manifest
        .map(|bytes| pool.archive.decode_base(bytes).map(|(_, entries)| entries))
        .transpose()
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    // Another workspace can pin this same ID while a draft is still based
    // on the original header. Validate the name and owner as a pair.
    let file = PackagePool::path(None);
    let pinned = PackagePool::path(Some(project_id));
    let incoming_name = if next.id_persisted && draft.contains_key(&pinned) {
        &pinned
    } else {
        &file
    };
    if previous.id_persisted
        && draft.contains_key(&file)
        && !base_manifest.is_some_and(|bytes| PackagePool::read(None, bytes).is_ok())
    {
        return Err("A file-owned delta requires its original resource base.".into());
    }
    let incoming = draft
        .get(incoming_name)
        .map(|bytes| {
            PackagePool::read((incoming_name == &pinned).then_some(project_id), bytes)
                .map(PackagePool::into_entries)
        })
        .transpose()
        .map_err(|e| e.to_string())?;
    for id in base.keys() {
        if !pool.archive.entries.contains_key(id) && after.contains_key(id) {
            return Err(format!(
                "Cannot restore purged resource {id} from a stale draft."
            ));
        }
    }
    for (id, entry) in &pool.archive.entries {
        if entry.protected
            && !base.get(id).is_some_and(|e| e.protected)
            && pool.current.get(id).map(|d| &d.content) != after.get(id).map(|d| &d.content)
        {
            return Err(format!(
                "Resource {id} was protected after the draft started."
            ));
        }
    }
    let mut blobs = BTreeMap::new();
    for (path, bytes) in draft {
        if path == incoming_name {
            continue;
        }
        if path == Path::new(crate::package::LINKS) || path.starts_with("Media") {
            return Err(
                "Cannot rebase media files or link permissions over shared changes.".into(),
            );
        }
        let key = Resource::of(bytes)?;
        if path.as_os_str() != blob_path(&key).as_os_str() {
            return Err("Unknown draft member or corrupt resource blob.".into());
        }
        if !known.contains(&key) {
            blobs.insert(key, bytes.clone());
        }
    }
    // Save the preimage first. If the draft edited and then removed a
    // declaration, its final retained selection must survive that removal.
    pool.retain_changes(&after, |_, key, bytes| {
        if !known.contains(key) {
            blobs.entry(key.clone()).or_insert_with(|| bytes.to_vec());
        }
        Ok(())
    })
    .map_err(|e| e.to_string())?;
    if let Some(entries) = incoming {
        merge_entries(&base, entries, &mut pool.archive.entries, &after)?;
    }
    if pool
        .media_paths()
        .any(|path| !collect::relative(path) || !media.contains(path))
    {
        return Err("Cannot rebase an unknown package media reference.".into());
    }
    check_archives(&pool.archive.entries, &after).map_err(|e| e.to_string())?;
    let required = dependencies(&pool.archive.entries, &next_states, &after);
    if !required.difference(&known).eq(blobs.keys()) {
        return Err("Missing or unreferenced draft resource blob.".into());
    }
    for (id, entry) in &pool.archive.entries {
        for version in &entry.versions {
            if let Content::Pattern { block, beats } = version
                && let Some(bytes) = blobs.get(block)
            {
                let text = std::str::from_utf8(bytes).map_err(|_| "Invalid pattern encoding.")?;
                format::validate_pattern_block(text, id.strip_prefix("pattern:").unwrap(), *beats)?;
            }
        }
    }
    let mut delta: Members = blobs
        .into_iter()
        .map(|(key, bytes)| (blob_path(&key), bytes))
        .collect();
    if !pool.archive.entries.is_empty() {
        let bytes = pool.archive.encode().map_err(|e| e.to_string())?;
        if pool.archive.original.as_ref() != Some(&bytes) {
            delta.insert(name, bytes);
        }
    }
    pool.archive.verify().map_err(|e| e.to_string())?;
    Ok(delta)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    const BASE: &str = concat!(
        "velto 1 id song\ntitle \"Draft\"\ntempo 120\nmeter 4/4\nbars 8\n",
        "track t \"Keys\"\nclip a 1:1 riff uid t:a\nclip b 2:1 bass uid t:b\nend\n",
        "pattern riff 1\nnote 1:1 C4 1 id one // keep\nnote 1:2 D4 1 id two\nend\n",
        "pattern bass 1\nnote 1:1 C3 1 id low\nend\nfinish\n"
    );

    fn root() -> (TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("mock.veltopack.workspace");
        fs::create_dir(&root).unwrap();
        (dir, root.join("project.velto"))
    }

    fn pool<'a>(path: &Path, text: &'a str) -> Pool<'a> {
        let (project, states) = format::parse_with_states(text).unwrap();
        Pool::open(path, &project, text, &states).unwrap()
    }

    fn members(path: &Path) -> Members {
        let dir = path.with_file_name(".velto-resources");
        fs::read_dir(dir)
            .unwrap()
            .map(|file| {
                let file = file.unwrap();
                let name = format!(".velto-resources/{}", file.file_name().to_str().unwrap());
                (PathBuf::from(name), fs::read(file.path()).unwrap())
            })
            .collect()
    }

    fn edit(path: &Path, previous: &str, text: &str) -> Members {
        let (next, states) = format::parse_with_states(text).unwrap();
        pool(path, previous)
            .preserve(
                path,
                &format::parse(previous).unwrap(),
                Some((&next, text, &states)),
                None,
                || Ok(()),
            )
            .unwrap();
        members(path)
    }

    #[test]
    fn rebase_combines_parallel_notes_patterns_and_clip_references() {
        let (_shared_dir, shared_path) = root();
        let (_private_dir, private_path) = root();
        let shared = BASE
            .replace("C4", "E4")
            .replace("C3", "A3")
            .replace("clip b", "clip c 3:1 riff uid t:c\nclip b");
        let private = |text: &str| {
            text.replace("D4", "F4")
                .replace("clip b", "clip d 4:1 pad uid t:d\nclip b")
                .replace(
                    "finish",
                    "pattern pad 1\nnote 1:1 F3 1 id pad_note\nend\nfinish",
                )
        };
        let candidate = private(&shared);
        let original = edit(&shared_path, BASE, &shared);
        let draft = edit(&private_path, BASE, &private(BASE));
        let changes =
            rebase_entries(None, &draft, &shared_path, &shared, &candidate, "song").unwrap();
        assert_eq!(members(&shared_path), original);
        assert_eq!(changes.len(), 4); // Manifest, private riff, pad and combined riff.
        for (path, data) in changes {
            assert!(path.starts_with(".velto-resources"));
            assert!(path.extension().unwrap() == "json" || !original.contains_key(&path));
            fs::write(shared_path.with_file_name(path), data).unwrap();
        }
        let merged = pool(&shared_path, &candidate);
        merged.verify_dependencies().unwrap();
        let riff = &merged.archive.entries["pattern:riff"];
        assert_eq!(riff.versions.len(), 4);
        assert_eq!(riff.head(), &merged.current["pattern:riff"].content);
        assert_eq!(merged.archive.entries["pattern:bass"].versions.len(), 2);
        let rows: BTreeMap<_, _> = merged
            .rows()
            .map(|row| (row["id"].as_str().unwrap().to_owned(), row))
            .collect();
        assert_eq!(rows["pattern:riff"]["users"], 2);
        assert_eq!(rows["pattern:riff"]["references"][1]["instance"], "t:c");
        assert_eq!(rows["pattern:pad"]["references"][0]["instance"], "t:d");
        assert!(
            rebase_entries(None, &draft, &shared_path, &candidate, &candidate, "song")
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn rebase_keeps_the_last_private_version_after_removing_a_declaration() {
        let (_shared_dir, path) = root();
        let (_private_dir, private_path) = root();
        let edited = BASE.replace("C4", "F4");
        let removed = BASE.replace("clip a 1:1 riff uid t:a\n", "").replace(
            &BASE[BASE.find("pattern riff").unwrap()..BASE.find("pattern bass").unwrap()],
            "",
        );
        edit(&private_path, BASE, &edited);
        let draft = edit(&private_path, &edited, &removed);
        let shared = BASE.replace("tempo 120", "tempo 125");
        let candidate = removed.replace("tempo 120", "tempo 125");
        let delta = rebase_entries(None, &draft, &path, &shared, &candidate, "song").unwrap();
        let archive = pool(&path, BASE).archive;
        let name = PathBuf::from(format!(".velto-resources/{}", archive.name()));
        let (_, entries) = archive.decode(&delta[&name]).unwrap();
        assert_eq!(
            entries["pattern:riff"].head(),
            &pool(&path, &edited).current["pattern:riff"].content
        );
    }

    #[test]
    fn rebase_retains_the_last_reference_lost_only_in_combination() {
        let (_dir, path) = root();
        let both = BASE.replace("clip a", "clip c 3:1 riff uid t:c\nclip a");
        let remove_first = |text: &str| text.replace("clip a 1:1 riff uid t:a\n", "");
        for branch in [BASE, remove_first(&both).as_str()] {
            assert!(
                rebase_entries(None, &Members::new(), &path, &both, branch, "song")
                    .unwrap()
                    .is_empty()
            );
        }
        let candidate = remove_first(BASE);
        let changes =
            rebase_entries(None, &Members::new(), &path, BASE, &candidate, "song").unwrap();
        assert_eq!(changes.len(), 2);
        let archive = pool(&path, BASE).archive;
        let (_, entries) = archive
            .decode(&changes[Path::new(&format!(".velto-resources/{}", archive.name()))])
            .unwrap();
        assert_eq!(
            entries["pattern:riff"].head(),
            &pool(&path, BASE).current["pattern:riff"].content
        );
        assert!(!path.with_file_name(".velto-resources").exists());
    }

    #[test]
    fn rebase_preserves_recording_identity_and_independent_protection() {
        let (_dir, path) = root();
        let mut archive = pool(&path, BASE).archive;
        let name = PathBuf::from(format!(".velto-resources/{}", archive.name()));
        let media = |frames| Content::Media {
            path: "Media/mock.wav".into(),
            attributes: format!("frames {frames} 48000"),
        };
        let take = "media:take";
        archive.entries.insert(
            take.into(),
            Entry {
                protected: false,
                recording_version: Some(media(900).version()),
                versions: vec![media(900), media(800)],
            },
        );
        let base = archive.encode().unwrap();
        archive.entries.get_mut(take).unwrap().protected = true;
        let draft = Members::from([(name.clone(), archive.encode().unwrap())]);
        let entry = archive.entries.get_mut(take).unwrap();
        entry.protected = false;
        entry.select(&media(700));
        archive.save(|| Ok(())).unwrap();
        let changes = rebase_entries(Some(&base), &draft, &path, BASE, BASE, "song").unwrap();
        let (_, merged) = archive.decode(&changes[&name]).unwrap();
        assert!(merged[take].protected);
        assert_eq!(merged[take].recording_version, Some(media(900).version()));
        assert_eq!(merged[take].head(), &media(700));
        assert_eq!(merged[take].versions.len(), 3);

        let shared = archive.encode().unwrap();
        archive.entries.get_mut(take).unwrap().recording_version = Some(media(700).version());
        let invalid = Members::from([(name.clone(), archive.encode().unwrap())]);
        assert!(rebase_entries(Some(&base), &invalid, &path, BASE, BASE, "song").is_err());
        archive.entries = merged;
        archive.save(|| Ok(())).unwrap();
        let unprotected = Members::from([(name.clone(), shared)]);
        assert!(
            rebase_entries(
                Some(&changes[&name]),
                &unprotected,
                &path,
                BASE,
                BASE,
                "song"
            )
            .is_err()
        );
    }

    #[test]
    fn rebase_refuses_purges_and_ambiguous_unused_selections() {
        let media = |seconds: u32| Content::Media {
            path: "Media/mock.wav".into(),
            attributes: seconds.to_string(),
        };
        let id = "media:take";
        let base = Entries::from([(
            id.into(),
            Entry {
                versions: vec![media(1), media(2)],
                ..Entry::default()
            },
        )]);
        let mut shared = base.clone();
        shared.get_mut(id).unwrap().select(&media(3));
        let mut missing = base.clone();
        missing.get_mut(id).unwrap().versions.remove(0);
        let mut conflicting = base.clone();
        conflicting.get_mut(id).unwrap().select(&media(4));
        for draft in [Entries::new(), missing, conflicting] {
            assert!(merge_entries(&base, draft, &mut shared, &Definitions::new()).is_err());
        }
        assert_eq!(shared[id].head(), &media(3));
    }

    #[test]
    fn rebase_rejects_new_protection_unknown_members_and_missing_dependencies() {
        let (_dir, path) = root();
        pool(&path, BASE)
            .protect("pattern:riff", true, || Ok(()))
            .unwrap();
        let before = members(&path);
        let rebase = |draft: &Members, candidate: &str| {
            rebase_entries(None, draft, &path, BASE, candidate, "song")
        };
        assert!(rebase(&Members::new(), &BASE.replace("C4", "E4")).is_err());
        assert!(rebase(&Members::new(), &BASE.replace("id song", "id other")).is_err());
        let unknown = BASE.replace("track t", "media copy \"Media/other.wav\" 2\ntrack t");
        assert!(rebase(&Members::new(), &unknown).is_err());
        let bytes = b"opaque".to_vec();
        let key = Resource::of(&bytes).unwrap();
        for member in [
            "project.velto",
            ".velto-links.json",
            "Media/take.wav",
            ".velto-resources/pool-other.json",
            "../other",
        ] {
            assert!(rebase(&Members::from([(member.into(), bytes.clone())]), BASE).is_err());
        }
        let candidate = BASE.replace("track t", &format!("plugin_state fx mock 1 {key}\ntrack t"));
        let mut draft = Members::from([(blob_path(&key), bytes)]);
        assert!(rebase(&draft, BASE).is_err());
        assert!(rebase(&Members::new(), &candidate).is_err());
        assert_eq!(rebase(&draft, &candidate).unwrap().len(), 2);
        draft.get_mut(&blob_path(&key)).unwrap().push(0);
        assert!(rebase(&draft, &candidate).is_err());
        assert_eq!(members(&path), before);
    }
}
