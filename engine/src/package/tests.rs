//! Inert project text, resource blocks and opaque marker bytes only.
use super::*;
use crate::plugin_state::resources::Resource;
use serde_json::json;
use tempfile::tempdir;

const TEXT: &str = "velto 1 id packaged\ntitle \"Test\"\ntempo 120\nmeter 4/4\nbars 4\ntrack t \"T\"\nend\nfinish\n";

fn member(path: &str, bytes: u64) -> Member {
    Member {
        path: path.into(),
        bytes,
    }
}

fn header(files: Vec<Member>) -> Header {
    Header {
        version: VERSION,
        media_mode: "copy".into(),
        files,
    }
}

fn raw(files: &[(&str, &[u8])]) -> Vec<u8> {
    let header = header(
        files
            .iter()
            .map(|(path, data)| member(path, data.len() as u64))
            .collect(),
    );
    let mut package = prefix(&serde_json::to_vec(&header).unwrap()).unwrap();
    let mut hash = Sha256::new_with_prefix(&package);
    for (_, bytes) in files {
        package.extend_from_slice(bytes);
        hash.update(Sha256::digest(bytes));
    }
    package.extend(hash.finalize());
    package
}

#[test]
fn copy_round_trip_selects_only_current_and_retained_content() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let resources = root.join(RESOURCES);
    fs::create_dir(&resources).unwrap();
    fs::create_dir(root.join("Media")).unwrap();
    let block = b"pattern riff 1\nend\n";
    let live = b"opaque";
    for data in [block.as_slice(), live.as_slice(), b"unowned"] {
        fs::write(
            resources.join(format!("{:x}.blob", Sha256::digest(data))),
            data,
        )
        .unwrap();
    }
    let text = format!(
        "\u{feff}{}",
        TEXT.replace(
            "track t",
            &format!(
                "media m \"Media/take.wav\" 3\nplugin_state fx missing 1 {}\ntrack t",
                Resource::of(live).unwrap()
            )
        )
        .replace('\n', "\r\n")
    );
    fs::write(root.join(PROJECT), &text).unwrap();
    fs::write(root.join("Media/take.wav"), b"first").unwrap();
    fs::write(root.join("Media/old.aif"), b"second").unwrap();
    let owner = format!("{:x}", Sha256::digest(b"project:packaged"));
    let manifest = json!({"format":2,"owner":owner,"entries":{
        "pattern:riff":{"protected":true,"versions":[
            {"kind":"pattern","block":Resource::of(block).unwrap(),"beats":4}
        ]},
        "media:removed":{"protected":false,"versions":[
            {"kind":"media","path":"Media/old.aif","attributes":"2"}
        ]}
    }});
    let pool = format!("{RESOURCES}/pool-{owner}.json");
    fs::write(root.join(&pool), manifest.to_string()).unwrap();
    let other = format!("{RESOURCES}/pool-{}.json", "1".repeat(64));
    for path in [
        "copy.velto-backup",
        "Media/private.wav",
        "settings.json",
        &other,
    ] {
        fs::write(root.join(path), b"private").unwrap();
    }
    let package = root.join("move.veltopack");
    let sent = write_indexed(root, &mut fs::File::create_new(&package).unwrap(), "copy").unwrap();
    let moved = tempdir().unwrap();
    let (mode, received) = unpack_indexed(&package, moved.path()).unwrap();
    assert_eq!(mode, "copy");
    assert_eq!(sent, received);
    assert_eq!(sent.len(), 6);
    assert_eq!(
        fs::read_to_string(moved.path().join(PROJECT)).unwrap(),
        text
    );
    assert_eq!(
        fs::read(moved.path().join("Media/old.aif")).unwrap(),
        b"second"
    );
    assert_eq!(
        fs::read(moved.path().join("Media/take.wav")).unwrap(),
        b"first"
    );
    assert_eq!(
        fs::read_to_string(moved.path().join(pool)).unwrap(),
        manifest.to_string()
    );
    for (path, hash) in sent {
        let bytes = fs::read(moved.path().join(path)).unwrap();
        assert_eq!(Sha256::digest(bytes)[..], hash);
    }
    assert_eq!(
        fs::read_dir(moved.path().join(RESOURCES)).unwrap().count(),
        3
    );
    assert!(!moved.path().join("Media/private.wav").exists());
    assert!(!moved.path().join("settings.json").exists());
    assert!(!moved.path().join("copy.velto-backup").exists());
}

#[test]
fn link_description_is_inert_and_does_not_embed_media() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let original = root.join("external.wav");
    let marker = b"private original";
    fs::write(&original, marker).unwrap();
    fs::create_dir(root.join("Media")).unwrap();
    let path = "Media/0001-item.wav";
    let link = root.join(path);
    #[cfg(unix)]
    std::os::unix::fs::symlink(&original, &link).unwrap();
    #[cfg(windows)]
    if let Err(e) = std::os::windows::fs::symlink_file(&original, &link) {
        // A Windows test runner need not have SeCreateSymbolicLinkPrivilege.
        assert!(e.raw_os_error() == Some(1314) || e.kind() == io::ErrorKind::PermissionDenied);
        fs::hard_link(&original, &link).unwrap();
    }
    let text = TEXT.replace("track t", &format!("media m \"{path}\" 1\ntrack t"));
    fs::write(root.join(PROJECT), text).unwrap();
    let descriptor = json!({"version":1,"files":[{
        "source":original,"path":path,"bytes":marker.len(),
        "fingerprint":format!("{:x}", Sha256::digest(marker))
    }]})
    .to_string();
    fs::write(root.join(LINKS), &descriptor).unwrap();
    assert!(write(root, &mut tempfile::tempfile().unwrap(), "copy").is_err());
    let package = root.join("link.veltopack");
    write(
        root,
        &mut fs::File::create_new(&package).unwrap(),
        "symlink",
    )
    .unwrap();
    let bytes = fs::read(&package).unwrap();
    assert!(!bytes.windows(marker.len()).any(|w| w == marker));
    let target = tempdir().unwrap();
    assert_eq!(unpack(&package, target.path()).unwrap(), "symlink");
    assert_eq!(
        fs::read_to_string(target.path().join(LINKS)).unwrap(),
        descriptor
    );
    assert_eq!(
        fs::read_dir(target.path().join("Media")).unwrap().count(),
        0
    );
    assert_eq!(fs::read(original).unwrap(), marker);
}

#[test]
fn mixed_inventory_separates_link_descriptors_and_checks_combined_quota() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("Media")).unwrap();
    let freeze = "Media/freeze_0123456789abcdef0123456789abcdef.wav";
    let mut text = TEXT.replace(
        "track t",
        &format!("media frozen_0123456789abcdef0123456789abcdef \"{freeze}\" 1\ntrack t"),
    );
    let mut entries = Vec::new();
    for n in 1..=4 {
        let path = format!("Media/{n:04}-original.wav");
        text = text.replace("track t", &format!("media m{n} \"{path}\" 1\ntrack t"));
        entries.push(json!({
            "source":root.join(format!("offline-{n}.wav")), "path":path,
            "bytes":256 * MIB, "fingerprint":"a".repeat(64)
        }));
    }
    fs::write(root.join(PROJECT), text).unwrap();
    let descriptor = root.join(LINKS);
    let mut index = json!({"version":1, "files":entries});
    fs::write(&descriptor, index.to_string()).unwrap();
    let encode = || write(root, &mut tempfile::tempfile().unwrap(), "symlink");
    assert!(encode().is_err());
    fs::write(root.join(freeze), b"f").unwrap();
    assert!(encode().unwrap_err().contains("quota"));
    index["files"][0]["bytes"] = json!(256 * MIB - 1);
    fs::write(&descriptor, index.to_string()).unwrap();
    let output = root.join("mixed.veltopack");
    write(root, &mut fs::File::create_new(&output).unwrap(), "symlink").unwrap();
    let moved = tempdir().unwrap();
    let (mode, files) = unpack_indexed(&output, moved.path()).unwrap();
    assert_eq!(mode, "symlink");
    assert_eq!(files.len(), 3);
    assert_eq!(fs::read(moved.path().join(freeze)).unwrap(), b"f");
    assert_eq!(fs::read_dir(moved.path().join("Media")).unwrap().count(), 1);
    let next = "Media/freeze_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.wav";
    assert!(check_freeze(root, "symlink", next, 1).is_err());
    for name in [freeze, "Media/0001-substitute.wav", "Media/freeze_A.wav"] {
        index["files"][0]["path"] = json!(name);
        fs::write(&descriptor, index.to_string()).unwrap();
        assert!(encode().is_err());
    }
    index["files"] = json!([]);
    fs::write(&descriptor, index.to_string()).unwrap();
    assert!(encode().is_err());
}

#[test]
fn rejects_unsafe_names_duplicates_and_unreachable_entries_even_with_valid_digest() {
    let dir = tempdir().unwrap();
    let input = dir.path().join("bad.veltopack");
    let root = dir.path().join("empty");
    fs::create_dir(&root).unwrap();
    for name in [
        "../escape.wav",
        "/escape.wav",
        r"C:\escape.wav",
        r"\\server\share\file.wav",
        "Media/../../escape.wav",
        r"Media/..\escape.wav",
        "Media//file.wav",
        "Media/COM1.wav",
        "Media/aux .wav",
        "Media/file:name.wav",
        "Media/a\0.wav",
        "Media/unused.wav",
        "Media/not-media.exe",
        ".velto-resources/not-a-hash.blob",
        PROJECT,
        LINKS,
        "backup.meta",
    ] {
        fs::write(
            &input,
            raw(&[(name, b"outside"), (PROJECT, TEXT.as_bytes())]),
        )
        .unwrap();
        assert!(unpack(&input, &root).is_err(), "{name:?}");
        assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
        assert!(!dir.path().join("escape.wav").exists());
    }
    let duplicate = header(vec![
        member("Media/A.wav", 1),
        member("Media/a.WAV", 1),
        member(PROJECT, 1),
    ]);
    assert!(duplicate.validate().is_err());
}

#[test]
fn rejects_bad_lengths_corruption_trailing_data_and_nonempty_workspace() {
    let dir = tempdir().unwrap();
    let input = dir.path().join("bad.veltopack");
    let workspace = tempdir().unwrap();
    let valid = raw(&[(PROJECT, TEXT.as_bytes())]);
    let mut huge = valid.clone();
    huge[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
    let mut corrupt = valid.clone();
    corrupt[valid.len() - 33] ^= 1;
    let mut version = header(vec![member(PROJECT, 0)]);
    version.version += 1;
    let mut wrong_version = prefix(&serde_json::to_vec(&version).unwrap()).unwrap();
    wrong_version.extend([0; 32]);
    for package in [
        vec![],
        huge,
        corrupt,
        wrong_version,
        valid[..valid.len() - 1].to_vec(),
        [valid.as_slice(), b"x"].concat(),
    ] {
        fs::write(&input, package).unwrap();
        assert!(unpack(&input, workspace.path()).is_err());
        assert_eq!(fs::read_dir(workspace.path()).unwrap().count(), 0);
    }
    fs::write(&input, valid).unwrap();
    let original = workspace.path().join(PROJECT);
    fs::write(&original, b"keep").unwrap();
    assert!(unpack(&input, workspace.path()).is_err());
    assert_eq!(fs::read(&original).unwrap(), b"keep");
}

#[test]
fn valid_container_checksum_cannot_substitute_a_missing_or_corrupt_blob() {
    let dir = tempdir().unwrap();
    let input = dir.path().join("bad.veltopack");
    let root = tempdir().unwrap();
    let original = b"opaque";
    let key = Resource::of(original).unwrap();
    let text = TEXT.replace(
        "finish",
        &format!("plugin_state fx missing 1 {key}\nfinish"),
    );
    let blob = format!("{RESOURCES}/{:x}.blob", Sha256::digest(original));
    for package in [
        raw(&[(PROJECT, text.as_bytes())]),
        raw(&[(&blob, b"forged"), (PROJECT, text.as_bytes())]),
        raw(&[(&blob, original), (PROJECT, TEXT.as_bytes())]),
    ] {
        fs::write(&input, package).unwrap();
        assert!(unpack(&input, root.path()).is_err());
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
    }
}

#[test]
fn declared_sizes_are_bounded_before_any_allocation_or_extraction() {
    assert!(header(vec![member(PROJECT, u64::MAX)]).validate().is_err());
    let mut large = header(vec![member(PROJECT, 1)]);
    for id in 0..5 {
        large
            .files
            .push(member(&format!("Media/{id}.wav"), 256 * MIB));
    }
    assert!(large.validate().is_err());
    let unknown = br#"{"version":1,"media_mode":"copy","files":[{"path":"project.velto","bytes":0,"symlink":"outside"}]}"#;
    assert!(serde_json::from_slice::<Header>(unknown).is_err());
}

#[test]
fn adapter_packages_unpack_with_their_referenced_state_blobs() {
    for (name, expected) in [
        (examples::CONTROLS, 1),
        (examples::EDITOR, 1),
        (examples::OFFLINE, 2),
    ] {
        let (dir, project) = examples::unpack(name);
        assert_eq!(project, dir.path().join(PROJECT));
        let source = fs::read_to_string(project).unwrap();
        let mut count = 0;
        for entry in fs::read_dir(dir.path().join(RESOURCES)).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|ext| ext == "blob") {
                let key = Resource::of(&fs::read(path).unwrap()).unwrap().to_string();
                assert!(
                    source.split_whitespace().any(|word| word == key),
                    "{name}: {key}"
                );
                count += 1;
            }
        }
        assert_eq!(count, expected, "{name}");
    }
}

#[test]
fn bundled_examples_round_trip_with_exact_bytes_and_resource_indices() {
    for name in [
        "assets/templates/Sketch.veltopack",
        "examples/FL-Studio.veltopack",
        "examples/Media.veltopack",
        examples::EDITOR,
        examples::CONTROLS,
        examples::OFFLINE,
    ] {
        let source = examples::path(name);
        let root = tempdir().unwrap();
        let (mode, index) = unpack_indexed(&source, root.path()).unwrap();
        let mut out = tempfile::NamedTempFile::new().unwrap();
        let actual = write_indexed(root.path(), out.as_file_mut(), &mode).unwrap();
        assert_eq!(actual, index, "{name}");
        assert_eq!(
            fs::read(out.path()).unwrap(),
            fs::read(&source).unwrap(),
            "{name}"
        );
    }
}
