//! Only temporary packages, inert project text and opaque resource bytes.
use super::*;

#[test]
fn managed_save_builds_one_candidate_and_binds_it_to_one_package_version() {
    let (_dir, mut shared) = fixture("copy", true);
    let (_other_dir, mut other) = fixture("copy", true);
    let before = text(&shared);
    let after = before.replace("finish", "track extra \"Extra\"\nend\nfinish");
    let entries = Entries::new();
    let start = CHECKOUTS.get();
    let (original, image, plan) = shared
        .preview_publication(&before, &after, &entries, None)
        .unwrap();
    assert!(other.publish_draft(&plan, &image).is_err());
    assert_eq!(fs::read(&other.package).unwrap(), original);

    fs::write(shared.root.join(FREEZE), b"late edit").unwrap();
    assert!(shared.publish_draft(&plan, &image).is_err());
    assert_eq!(fs::read(&shared.package).unwrap(), original);
    assert_eq!(text(&shared), before);
    fs::write(shared.root.join(FREEZE), MARKER).unwrap();
    shared.publish_draft(&plan, &image).unwrap();
    assert_eq!(CHECKOUTS.get() - start, 1);
    assert_eq!(fs::read(&shared.package).unwrap(), image);
    assert_eq!(text(&shared), after);
    assert!(shared.publish_draft(&plan, &image).is_err());
}

#[test]
fn publication_preview_matches_the_package_and_round_trips_media() {
    for mode in ["copy", "symlink"] {
        let (_dir, mut shared) = fixture(mode, true);
        let before = text(&shared);
        let after = with_media(&before, "third", NEW).replace('\n', "\r\n");
        let entries = Entries::from([(PathBuf::from(NEW), MARKER.to_vec())]);
        let original = fs::read(&shared.package).unwrap();
        let (old, new, plan) = shared
            .preview_publication(&before, &after, &entries, None)
            .unwrap();
        assert_eq!(old, original);
        assert_eq!(
            shared
                .preview_publication(&before, &after, &entries, None)
                .unwrap()
                .1,
            new
        );
        assert_eq!(
            shared.snapshot_delta(&old).unwrap(),
            (before.clone(), Entries::new())
        );
        assert_eq!(
            shared.snapshot_delta(&new).unwrap(),
            (after.clone(), entries.clone())
        );
        assert_eq!(fs::read(&shared.package).unwrap(), original);
        assert_eq!(text(&shared), before);
        assert!(!shared.root.join(NEW).exists());
        assert!(!shared.dirty());
        shared.publish_draft(&plan, &new).unwrap();
        assert_eq!(fs::read(&shared.package).unwrap(), new);
        let (source, retained) = shared.snapshot_delta(&old).unwrap();
        assert_eq!(source, before);
        assert!(retained.keys().any(|key| manifest(key)));
        assert!(!retained.contains_key(Path::new(NEW)));
        publish(&mut shared, &after, &source, &retained);
        assert_eq!(text(&shared), before);
        assert_eq!(fs::read(shared.root.join(NEW)).unwrap(), MARKER);
    }
}

#[test]
fn managed_save_rejects_a_history_mismatch_before_installing_any_members() {
    let (_dir, mut shared) = fixture("copy", false);
    let source = with_media(SOURCE, "new", NEW);
    let entries = Entries::from([(PathBuf::from(NEW), MARKER.to_vec())]);
    let history = Some(b"prepared history".as_slice());
    let (original, preview, plan) = shared
        .preview_publication(SOURCE, &source, &entries, history)
        .unwrap();
    let before = Version::read(shared.project()).unwrap();
    for changed in [None, Some(b"modified history".as_slice())] {
        let (_, other, _) = shared
            .preview_publication(SOURCE, &source, &entries, changed)
            .unwrap();
        let reason = shared.publish_draft(&plan, &other).unwrap_err();
        assert!(reason.contains("save preview"), "{reason}");
        shared.verify_original().unwrap();
        before.verify(shared.project()).unwrap();
        assert_eq!(fs::read(&shared.package).unwrap(), original);
        assert!(!shared.root.join(NEW).exists());
        assert!(!shared.dirty());
    }
    shared.publish_draft(&plan, &preview).unwrap();
    assert_eq!(fs::read(&shared.package).unwrap(), preview);
    assert_eq!(shared.saved_history().unwrap().as_deref(), history);
}

#[test]
fn standalone_preview_matches_force_save_and_guards_the_prepared_bytes() {
    let (_dir, mut shared) = fixture("copy", true);
    let original = fs::read(&shared.package).unwrap();
    let before = text(&shared);
    assert_eq!(
        shared.preview_save(&before).unwrap(),
        (original.clone(), original.clone())
    );
    let draft = shared.fork_draft(false).unwrap();
    assert!(draft.preview_save(&before).is_err());
    assert!(
        draft
            .preview_publication(&before, &before, &Entries::new(), None)
            .is_err()
    );
    assert!(draft.snapshot_delta(&original).is_err());
    let after = before.replace("Test", "Changed");
    fs::write(shared.project(), &after).unwrap();
    let (old, new) = shared.preview_save(&after).unwrap();
    assert_eq!(old, original);
    assert_eq!(fs::read(&shared.package).unwrap(), original);
    assert!(shared.dirty());
    fs::write(shared.project(), before.replace("Test", "Late edit")).unwrap();
    assert!(shared.save_previewed(&new).is_err());
    assert_eq!(fs::read(&shared.package).unwrap(), original);
    fs::write(shared.project(), &after).unwrap();
    shared.save_previewed(&new).unwrap();
    assert_eq!(fs::read(&shared.package).unwrap(), new);
    fs::write(shared.project(), &before).unwrap();
    assert_eq!(
        shared.preview_save(&before).unwrap(),
        (new, original.clone())
    );
    shared.save_force().unwrap();
    assert_eq!(fs::read(&shared.package).unwrap(), original);
    fs::write(shared.root.join(FREEZE), b"tampered").unwrap();
    assert!(shared.preview_save(&before).is_err());
    assert!(shared.snapshot_delta(&original).is_err());
}

#[test]
fn direct_preview_accepts_one_bom_but_binds_the_exact_packaged_bytes() {
    let (_dir, mut shared) = fixture("copy", false);
    let source = SOURCE.replace("Test", "Changed").replace('\n', "\r\n");
    let raw = format!("\u{feff}{source}");
    fs::write(shared.project(), &raw).unwrap();
    assert!(shared.preview_save(SOURCE).is_err());
    assert!(shared.preview_save(&raw).is_err());
    assert!(shared.preview_save(&source.replace("\r\n", "\n")).is_err());
    let (original, preview) = shared.preview_save(&source).unwrap();
    fs::write(shared.project(), &source).unwrap();
    assert!(shared.save_previewed(&preview).is_err());
    assert_eq!(fs::read(&shared.package).unwrap(), original);
    fs::write(shared.project(), &raw).unwrap();
    shared.save_previewed(&preview).unwrap();
    let path = shared.package.clone();
    drop(shared);
    assert_eq!(text(&Workspace::open(&path).unwrap()), raw);
}

#[test]
fn previews_reject_stale_heads_and_invalid_overlays_without_writing() {
    let (dir, shared) = fixture("copy", false);
    let before = fs::read(&shared.package).unwrap();
    let empty = Entries::new();
    assert!(
        shared
            .preview_publication("stale", SOURCE, &empty, None)
            .is_err()
    );
    assert!(
        shared
            .preview_publication(SOURCE, "invalid", &empty, None)
            .is_err()
    );
    for name in ["../outside", "Media/piano.wav", PROJECT, NEW] {
        let entries = Entries::from([(PathBuf::from(name), MARKER.to_vec())]);
        assert!(
            shared
                .preview_publication(SOURCE, SOURCE, &entries, None)
                .is_err()
        );
    }
    assert!(!shared.dirty());
    assert_eq!(fs::read(&shared.package).unwrap(), before);
    let mut replacement = NamedTempFile::new_in(dir.path()).unwrap();
    replacement.write_all(&before).unwrap();
    replacement.persist(&shared.package).unwrap();
    assert!(
        shared
            .preview_publication(SOURCE, SOURCE, &empty, None)
            .is_err()
    );
    assert!(shared.preview_save(SOURCE).is_err());
    assert!(shared.snapshot_delta(&before).is_err());
}

// Give even malformed inventories a correct trailer. The package decoder
// must still enforce membership, identity, paths, UTF-8 and blob fingerprints.
fn package_bytes(mode: &str, members: &[(&str, &[u8])]) -> Vec<u8> {
    let mut members = members.to_vec();
    members.sort_by_key(|(path, _)| *path);
    let files: Vec<_> = members
        .iter()
        .map(|(path, data)| serde_json::json!({"path":path,"bytes":data.len()}))
        .collect();
    let header = serde_json::json!({"version":1,"media_mode":mode,"files":files}).to_string();
    let mut bytes = b"VELTOPK\0".to_vec();
    bytes.extend((header.len() as u32).to_le_bytes());
    bytes.extend(header.as_bytes());
    let mut digest = Sha256::new_with_prefix(&bytes);
    for (_, data) in members {
        digest.update(Sha256::digest(data));
        bytes.extend_from_slice(data);
    }
    bytes.extend(digest.finalize());
    bytes
}

#[test]
fn snapshot_checks_integrity_identity_paths_and_immutable_bytes() {
    let (_dir, shared) = fixture("copy", true);
    let before = fs::read(&shared.package).unwrap();
    let source = text(&shared);
    let project = (PROJECT, SOURCE.as_bytes());
    let mut corrupt = before.clone();
    *corrupt.last_mut().unwrap() ^= 1;
    let mut invalid_magic = before.clone();
    invalid_magic[0] ^= 1;
    let other = SOURCE.replace("packaged", "unrelated");
    let blob = format!(".velto-resources/{:x}.blob", Sha256::digest(MARKER));
    let plugin = SOURCE.replace(
        "track t",
        &format!(
            "plugin_state fx missing 1 {}\ntrack t",
            Resource::of(MARKER).unwrap()
        ),
    );
    for snapshot in [
        corrupt,
        invalid_magic,
        before[..before.len() - 1].to_vec(),
        package_bytes("copy", &[(PROJECT, &[0xff])]),
        package_bytes("copy", &[(PROJECT, other.as_bytes())]),
        package_bytes("copy", &[("../escape", MARKER), project]),
        package_bytes("copy", &[("Media/unowned.wav", MARKER), project]),
        package_bytes("copy", &[(NEW, MARKER), (NEW, MARKER), project]),
        package_bytes(
            "copy",
            &[(&blob, &[0; MARKER.len()]), (PROJECT, plugin.as_bytes())],
        ),
        package_bytes(
            "copy",
            &[
                (FREEZE, b"changed"),
                ("Media/piano.wav", b"inert"),
                (PROJECT, source.as_bytes()),
            ],
        ),
        package_bytes(
            "symlink",
            &[(package::LINKS, br#"{"version":1,"files":[]}"#), project],
        ),
    ] {
        assert!(shared.snapshot_delta(&snapshot).is_err());
    }
    assert_eq!(fs::read(&shared.package).unwrap(), before);
    assert!(!shared.dirty());
}

#[test]
fn snapshot_restores_only_missing_blobs_and_keeps_later_protection() {
    let (_dir, mut shared) = fixture("copy", false);
    let blob = format!(".velto-resources/{:x}.blob", Sha256::digest(MARKER));
    let key = Resource::of(MARKER).unwrap();
    let source = SOURCE.replace(
        "track t",
        &format!("plugin_state fx missing 1 {key}\ntrack t"),
    );
    let with_bom = format!("\u{feff}{source}");
    let snapshot = package_bytes("copy", &[(&blob, MARKER), (PROJECT, with_bom.as_bytes())]);
    let (restored, entries) = shared.snapshot_delta(&snapshot).unwrap();
    assert_eq!(restored, source);
    assert_eq!(
        entries,
        Entries::from([(PathBuf::from(&blob), MARKER.to_vec())])
    );
    publish(&mut shared, SOURCE, &source, &entries);
    assert!(shared.snapshot_delta(&snapshot).unwrap().1.is_empty());

    let owner = format!("{:x}", Sha256::digest("project:packaged"));
    let name = format!(".velto-resources/pool-{owner}.json");
    let pattern = b"pattern riff 1\nend\n";
    let block = format!(".velto-resources/{:x}.blob", Sha256::digest(pattern));
    let archive = |protected| {
        serde_json::json!({"format":2,"owner":owner,"entries":{
            "pattern:riff":{"protected":protected,"versions":[
                {"kind":"pattern","block":Resource::of(pattern).unwrap(),"beats":4}
            ]}
        }})
        .to_string()
    };
    let historical = package_bytes(
        "copy",
        &[
            (&blob, MARKER),
            (&block, pattern),
            (&name, archive(false).as_bytes()),
            (PROJECT, source.as_bytes()),
        ],
    );
    let entries = Entries::from([
        (PathBuf::from(&block), pattern.to_vec()),
        (PathBuf::from(&name), archive(true).into_bytes()),
    ]);
    publish(&mut shared, &source, &source, &entries);
    let (_, retained) = shared.snapshot_delta(&historical).unwrap();
    let data = retained
        .get(Path::new(&name))
        .unwrap_or(&entries[Path::new(&name)]);
    let pool: serde_json::Value = serde_json::from_slice(data).unwrap();
    assert_eq!(pool["entries"]["pattern:riff"]["protected"], true);
}

#[test]
fn snapshot_never_relinks_an_external_original() {
    let (dir, shared) = fixture("symlink", false);
    let original = dir.path().join("absent.wav");
    let path = "Media/0001-original.wav";
    let source = with_media(SOURCE, "outside", path);
    let links = serde_json::json!({"version":1,"files":[{
        "source":original,"path":path,"bytes":1,"fingerprint":"1".repeat(64)
    }]})
    .to_string();
    let snapshot = package_bytes(
        "symlink",
        &[
            (package::LINKS, links.as_bytes()),
            (PROJECT, source.as_bytes()),
        ],
    );
    assert!(shared.snapshot_delta(&snapshot).is_err());
    assert!(!original.exists());
    assert!(!shared.root.join(path).exists());
    assert!(!shared.dirty());
}
