//! Opaque bytes and private temporary directories only.
use super::*;
use std::fs;

#[test]
fn ara_archive_is_bounded_immutable_and_local_to_the_checkout() {
    let first = tempfile::tempdir().unwrap();
    let second = tempfile::tempdir().unwrap();
    let project = first.path().join("project.velto");
    let other = second.path().join("project.velto");
    let data = b"opaque archive\0component\0controller\xff";
    assert!(store(&project, &[]).is_err());
    assert!(!first.path().join(".velto-resources").exists());
    let digest = store(&project, data).unwrap();
    assert_eq!(digest, format!("{:x}", Sha256::digest(data)));
    assert_eq!(store(&project, data).unwrap(), digest);
    assert_eq!(load(&project, &digest).unwrap(), data);
    assert!(load(&other, &digest).is_err());
    for bad in [
        digest.to_ascii_uppercase(),
        digest[1..].to_owned(),
        format!("../{digest}"),
        format!("{digest}:stream"),
        "z".repeat(64),
    ] {
        assert!(load(&project, &bad).is_err());
    }
    let path = project.with_file_name(member(&digest).unwrap());
    let corrupt = vec![0xaa; data.len()];
    fs::write(&path, &corrupt).unwrap();
    assert!(load(&project, &digest).is_err());
    assert!(store(&project, data).is_err());
    assert_eq!(fs::read(&path).unwrap(), corrupt);
    for size in [0, LIMIT + 1] {
        File::create(&path).unwrap().set_len(size).unwrap();
        assert!(load(&project, &digest).is_err());
        assert!(store(&project, data).is_err());
        assert_eq!(path.metadata().unwrap().len(), size);
    }
}

#[test]
fn ara_archive_quota_counts_live_state_before_publishing_a_blob() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("quota.veltopack.workspace");
    fs::create_dir(&root).unwrap();
    let project = root.join("project.velto");
    let mut source =
        String::from("velto 1 id test\ntitle \"Quota\"\ntempo 120\nmeter 4/4\nbars 4\n");
    for i in 1..=4 {
        source.push_str(&format!(
            "plugin_state fx{i} mock 1 sha256:{LIMIT}:{i:064x}\n"
        ));
    }
    source.push_str("track t \"Track\"\nend\nfinish\n");
    fs::write(&project, source).unwrap();
    let error = store(&project, b"too much").unwrap_err();
    assert!(error.contains("quota"), "{error}");
    assert!(!root.join(".velto-resources").exists());
}

#[test]
fn ara_archive_rejects_aliases_without_replacing_the_original() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project.velto");
    let payload = b"same bytes";
    let digest = store(&project, payload).unwrap();
    let path = project.with_file_name(member(&digest).unwrap());
    let alias = root.path().join("original");
    fs::hard_link(&path, &alias).unwrap();
    assert!(load(&project, &digest).is_err());
    assert!(store(&project, payload).is_err());
    assert_eq!(fs::read(&alias).unwrap(), payload);
    #[cfg(unix)]
    {
        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(&alias, &path).unwrap();
        assert!(load(&project, &digest).is_err());
        assert!(store(&project, payload).is_err());
        assert_eq!(fs::read(alias).unwrap(), payload);
    }
}
