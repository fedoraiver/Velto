//! File status only. No catalog walk, decoding or playback.
use super::*;
use std::fs;

fn fixture() -> (tempfile::TempDir, PathBuf, Project, Directories) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let project = root.join("project.velto");
    fs::create_dir_all(root.join("granted/sub")).unwrap();
    fs::write(root.join("granted/sub/marker.wav"), b"first").unwrap();
    fs::write(root.join("granted/unlisted.wav"), b"unlisted").unwrap();
    fs::write(root.join("outside.wav"), b"outside").unwrap();
    let mut p = crate::format::parse(
        "velto 1 id check\ntitle \"Check\"\ntempo 120\nmeter 4/4\nbars 4\ntrack t \"T\"\nend\nfinish",
    )
    .unwrap();
    p.media = (0..BATCH + 3)
        .map(|i| Source {
            id: format!("s{i}"),
            path: format!("granted/sub/missing{i}.wav"),
            duration_seconds: None,
            sample_rate: None,
            frames: None,
            line: 0,
        })
        .collect();
    p.media[0].path = "granted/sub/marker.wav".into();
    p.media[BATCH].path = "granted/sub/marker.wav".into();
    p.media[BATCH + 1].path = "outside.wav".into();
    p.media[BATCH + 2].path = "granted/../outside.wav".into();
    let grants = Directories::new(vec![root.join("granted")]).unwrap();
    (dir, project, p, grants)
}

#[test]
fn media_index_batches_only_granted_names_and_coalesces_across_batches() {
    let (_dir, path, p, mut grants) = fixture();
    grants.index.bind(&path, &p.id);
    let (tx, rx) = mpsc::sync_channel(p.media.len());
    grants.index.scan(&grants.roots, &p.media, tx);
    let batches: Vec<_> = rx.into_iter().collect();
    assert_eq!(batches.len(), 2);
    assert_eq!(batches[0][0], Some("available"));
    assert!(batches[0][1..].iter().all(|s| *s == Some("missing")));
    assert_eq!(batches[1], [None; BATCH]);
    assert_eq!(grants.index.files.len(), BATCH);
    assert!(!grants.index.files.contains_key("granted/unlisted.wav"));
    for source in &p.media[BATCH + 1..] {
        assert!(!grants.index.files.contains_key(&source.path));
        assert!(grants.checked_path(&path, &source.path).is_err());
    }
}

#[test]
fn media_index_limits_cached_paths_and_keeps_overflow_visible() {
    let (_dir, path, p, mut grants) = fixture();
    grants.index.bind(&path, &p.id);
    // Fill the lexical cache without creating or probing any of these names.
    for n in 0..crate::package::MAX_MEDIA {
        let name = format!("granted/{n}.wav");
        if grants.index.entry(&grants.roots, &name).is_none() {
            break;
        }
    }
    assert!(grants.index.files.len() <= crate::package::MAX_MEDIA);
    assert!(grants.index.bytes <= MAX_PATH_BYTES);
    assert!(
        grants
            .index
            .entry(&grants.roots, &p.media[0].path)
            .is_none()
    );
    let rows = grants.check_references(&path, &p, None).unwrap();
    assert_eq!(rows[0]["state"], "available");
    assert!(grants.index.files.is_empty());
    assert_eq!(grants.index.bytes, 0);
    grants.check_references(&path, &p, None).unwrap();
    assert!(grants.index.files.contains_key(&p.media[0].path));
}

#[test]
fn media_index_refreshes_status_relinks_and_pins_without_reordering_rows() {
    let (_dir, path, mut p, mut grants) = fixture();
    let name = &p.media[0].path;
    let marker = path.with_file_name(name);
    let (_, hash) = grants.read(&path, name, None).unwrap();
    let rows = grants.check_references(&path, &p, None).unwrap();
    assert_eq!(rows.len(), p.media.len());
    for (row, source) in rows.iter().zip(&p.media) {
        assert_eq!(row["id"], source.id);
        assert_eq!(row["state"], explicit(&path, &source.path));
    }
    fs::write(&marker, b"other").unwrap();
    assert!(grants.read(&path, name, Some(&hash)).is_err());
    fs::remove_file(&marker).unwrap();
    let rows = grants.check_references(&path, &p, None).unwrap();
    assert_eq!(rows[0]["state"], "missing");
    assert_eq!(rows[BATCH]["state"], "missing");
    fs::create_dir(&marker).unwrap();
    p.media[1].path = "granted/unlisted.wav".into();
    let rows = grants.check_references(&path, &p, None).unwrap();
    assert_eq!(rows[0]["state"], "not_file");
    assert_eq!(rows[1]["state"], "available");
    assert!(!grants.index.files.contains_key("granted/sub/missing1.wav"));
    assert!(grants.index.files.contains_key("granted/unlisted.wav"));
    assert_eq!(
        grants.index.bytes,
        grants
            .index
            .files
            .iter()
            .map(|(k, e)| e.bytes(k))
            .sum::<usize>()
    );
}

#[test]
fn media_index_single_checks_grant_replacement_and_project_changes_are_isolated() {
    let (dir, path, mut p, mut grants) = fixture();
    let one = grants.check_references(&path, &p, Some("s0")).unwrap();
    assert_eq!(one, [json!({"id":"s0","state":"available"})]);
    assert!(grants.check_references(&path, &p, Some("absent")).is_err());
    assert!(grants.index.files.is_empty());
    grants.check_references(&path, &p, None).unwrap();
    assert!(!grants.index.files.is_empty());
    p.id = "next".into();
    grants.check_references(&path, &p, Some("s0")).unwrap();
    assert!(grants.index.files.is_empty());
    grants.check_references(&path, &p, None).unwrap();
    let other = dir
        .path()
        .canonicalize()
        .unwrap()
        .join("other/project.velto");
    let rows = grants.check_references(&other, &p, None).unwrap();
    assert_eq!(rows[0]["state"], "missing");
    assert!(grants.index.files.is_empty());
    grants.check_references(&path, &p, None).unwrap();
    grants = Directories::new(Vec::new()).unwrap();
    // Existing foreground metadata semantics confer no background or byte access.
    let rows = grants.check_references(&path, &p, None).unwrap();
    assert_eq!(rows[0]["state"], "available");
    assert!(grants.index.files.is_empty());
    assert!(grants.read(&path, &p.media[0].path, None).is_err());
}

#[cfg(unix)]
#[test]
fn media_index_rechecks_parent_links_before_each_refresh() {
    let (dir, path, p, mut grants) = fixture();
    grants.check_references(&path, &p, None).unwrap();
    let sub = dir.path().join("granted/sub");
    let moved = dir.path().join("moved");
    fs::rename(&sub, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &sub).unwrap();
    let (tx, rx) = mpsc::sync_channel(p.media.len());
    grants.index.scan(&grants.roots, &p.media, tx);
    assert!(rx.into_iter().flatten().all(|state| state.is_none()));
    assert!(grants.read(&path, &p.media[0].path, None).is_err());
}
