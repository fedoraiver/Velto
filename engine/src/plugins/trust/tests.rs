//! Synthetic identities and temporary files only. No executable, dialog,
//! real profile, registry key or plug-in host participates in these tests.
use super::*;
use std::{fs, path::PathBuf};

fn fixture() -> (tempfile::TempDir, PathBuf, Identity) {
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("temporary.json");
    let path = dir
        .path()
        .canonicalize()
        .unwrap()
        .join("Drift.vst3")
        .display()
        .to_string();
    let module = format!("{:x}", Sha256::digest(path.as_bytes()));
    let plugin = Identity::new(
        PluginFormat::Vst3,
        "0102030405060708090A0B0C0D0E0F10",
        &module,
        &path,
        &"a".repeat(64),
    );
    (dir, settings, plugin)
}

fn pin(identity: &Identity) -> Option<Pin> {
    assert!(identity.valid());
    let binary = PathBuf::from(&identity.path).with_extension("fixture");
    fs::create_dir_all(binary.parent().unwrap()).unwrap();
    let file = File::options()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(&binary)
        .unwrap();
    Some(Pin { binary, file })
}

fn request(
    settings: &Path,
    devices: &[Identity],
    mut answer: impl FnMut(&Identity, Status) -> Choice,
) -> Option<Permit> {
    decide(
        Some(Store::open(settings).unwrap()),
        devices
            .iter()
            .enumerate()
            .map(|(i, d)| (d.clone(), format!("track:{i}"))),
        pin,
        |identity, _, status| answer(identity, status),
    )
}

fn remember(settings: &Path, plugin: &Identity) -> String {
    request(settings, std::slice::from_ref(plugin), |_, _| {
        Choice::Remember
    })
    .unwrap()
    .commit()
    .unwrap();
    list(settings).unwrap()["entries"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn plugin_trust_mixed_chain_decline_and_cancel_discard_pending_choices() {
    let (_dir, settings, a) = fixture();
    let b = Identity::new(
        PluginFormat::Clap,
        "org.Demo.Fx",
        &a.module_id,
        &a.path,
        &a.fingerprint,
    );
    let c = Identity::new(
        PluginFormat::Clap,
        "org.demo.fx",
        &a.module_id,
        &a.path,
        &a.fingerprint,
    );
    let chain = [a.clone(), b.clone(), b.clone(), c.clone()];
    remember(&settings, &a);
    let mut asked = Vec::new();
    assert!(
        request(&settings, &chain, |identity, _| {
            asked.push(identity.clone());
            if identity == &b {
                Choice::Remember
            } else {
                Choice::Deny
            }
        })
        .is_none()
    );
    assert_eq!(asked, [b.clone(), c.clone()]);
    let permit = request(&settings, &chain, |_, _| Choice::Remember).unwrap();
    drop(permit);
    assert_eq!(
        list(&settings).unwrap()["entries"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    request(&settings, &chain, |identity, _| {
        if identity == &b {
            Choice::Remember
        } else {
            Choice::Once
        }
    })
    .unwrap()
    .commit()
    .unwrap();
    let mut once = Vec::new();
    request(&settings, &chain, |identity, _| {
        once.push(identity.clone());
        Choice::Once
    })
    .unwrap()
    .commit()
    .unwrap();
    assert_eq!(once, [c]);
}

#[test]
fn plugin_trust_reopen_ara_and_editor_need_exact_verified_identity() {
    let (dir, settings, a) = fixture();
    let original = remember(&settings, &a);
    assert!(a.matches(a.format, &a.class_id, &a.module_id, &a.fingerprint));
    assert!(!a.matches(a.format, &a.class_id, "other", &a.fingerprint));
    // A different placement (including an ARA clip) can reuse the same
    // verified binary. Class, format, path and fingerprint are independent.
    for instance in ["instrument", "region:clip"] {
        decide(
            Some(Store::open(&settings).unwrap()),
            [(a.clone(), instance.into())],
            pin,
            |_, _, _| panic!("Unexpected repeat prompt"),
        )
        .unwrap()
        .commit()
        .unwrap();
    }
    let mut updated = a.clone();
    updated.fingerprint = "b".repeat(64);
    assert!(!a.matches(a.format, &a.class_id, &a.module_id, &updated.fingerprint));
    let mut moved = a.clone();
    moved.path = dir
        .path()
        .join("other")
        .join("Drift.vst3")
        .display()
        .to_string();
    moved.module_id = format!("{:x}", Sha256::digest(moved.path.as_bytes()));
    let other = Identity::new(
        a.format,
        &"D".repeat(32),
        &a.module_id,
        &a.path,
        &a.fingerprint,
    );
    let clap = Identity::new(
        PluginFormat::Clap,
        &a.class_id,
        &a.module_id,
        &a.path,
        &a.fingerprint,
    );
    for plugin in [moved, other, clap] {
        assert!(
            request(&settings, &[plugin], |_, status| {
                assert!(status == Status::New);
                Choice::Deny
            })
            .is_none()
        );
    }
    request(&settings, &[updated], |_, status| {
        assert!(status == Status::Updated);
        Choice::Remember
    })
    .unwrap()
    .commit()
    .unwrap();
    assert!(revoke(&settings, &original).is_err());
    assert_eq!(
        list(&settings).unwrap()["entries"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert!(request(&settings, &[a], |_, _| Choice::Deny).is_none());
}

#[test]
fn plugin_trust_revocation_invalidates_queued_use_and_late_remember() {
    let (_dir, settings, a) = fixture();
    let id = remember(&settings, &a);
    let queued = request(&settings, std::slice::from_ref(&a), |_, _| panic!()).unwrap();
    let mut b = a.clone();
    b.fingerprint = "b".repeat(64);
    let late = request(&settings, &[b], |_, _| Choice::Remember).unwrap();
    assert!(revoke(&settings, "stale").is_err());
    assert_eq!(
        revoke(&settings, &id).unwrap()["entries"],
        serde_json::json!([])
    );
    assert!(queued.commit().is_err());
    assert!(late.commit().is_err());
    assert!(request(&settings, std::slice::from_ref(&a), |_, _| Choice::Deny).is_none());
    let fresh = remember(&settings, &a);
    assert_ne!(fresh, id);
    assert!(revoke(&settings, &id).is_err());
    let lease = request(&settings, &[a], |_, _| panic!())
        .unwrap()
        .commit()
        .unwrap();
    assert!(revoke(&settings, &fresh).is_err());
    drop(lease);
    assert!(revoke(&settings, &fresh).is_ok());
}

#[test]
fn plugin_trust_unavailable_scope_cannot_read_or_write_even_with_a_valid_binary() {
    let (_dir, settings, plugin) = fixture();
    let id = remember(&settings, &plugin);
    for answer in [Choice::Deny, Choice::Remember, Choice::Once] {
        let decision = decide(
            None,
            [(plugin.clone(), "clip".into())],
            |_| panic!(),
            |_, _, status| {
                assert!(status == Status::Unavailable);
                answer
            },
        );
        assert_eq!(decision.is_some(), answer == Choice::Once);
    }
    assert_eq!(list(&settings).unwrap()["entries"][0]["id"], id);
}

#[test]
fn plugin_trust_missing_module_at_commit_cannot_leave_a_grant() {
    let (_dir, settings, plugin) = fixture();
    let pending = request(&settings, std::slice::from_ref(&plugin), |_, _| {
        Choice::Remember
    })
    .unwrap();
    let binary = PathBuf::from(&plugin.path).with_extension("fixture");
    fs::rename(&binary, binary.with_extension("moved")).unwrap();
    assert!(pending.commit().is_err());
    assert_eq!(list(&settings).unwrap()["entries"], serde_json::json!([]));
}

#[test]
fn plugin_trust_corrupt_copied_and_unverified_records_never_silence_a_prompt() {
    let (dir, settings, a) = fixture();
    remember(&settings, &a);
    let other_settings = dir.path().join("other.json");
    assert_eq!(
        list(&other_settings).unwrap()["entries"],
        serde_json::json!([])
    );
    let original = Store::open(&settings).unwrap();
    let copy = Store::open(&other_settings).unwrap();
    let version = original.lock().unwrap().version.unwrap();
    fs::copy(original.path("test-head"), copy.path("test-head")).unwrap();
    fs::copy(original.data(&version), copy.data(&version)).unwrap();
    assert!(list(&other_settings).is_err());
    for store in [None, Some(Store::open(&settings).unwrap())] {
        assert!(
            decide(
                store,
                [(a.clone(), "fixture".into())],
                |_| None,
                |_, _, status| {
                    assert!(status == Status::Unavailable);
                    Choice::Remember
                }
            )
            .is_none()
        );
    }
    let stale = request(&settings, std::slice::from_ref(&a), |_, _| panic!()).unwrap();
    fs::write(original.data(&version), b"damaged").unwrap();
    assert!(stale.commit().is_err());
    assert!(list(&settings).is_err());
    request(&settings, &[a], |_, status| {
        assert!(status == Status::Unavailable);
        Choice::Once
    })
    .unwrap()
    .commit()
    .unwrap();
    assert!(list(&settings).is_err());
}

pub(crate) fn check_abandoned_remember(abandon: impl FnOnce(Permit, &Path)) {
    let (_dir, settings, identity) = fixture();
    let ask = || {
        request(&settings, std::slice::from_ref(&identity), |_, status| {
            assert!(matches!(status, Status::New));
            Choice::Remember
        })
        .unwrap()
    };
    abandon(ask(), &settings);
    assert_eq!(list(&settings).unwrap()["entries"], serde_json::json!([]));
    let mut prompted = false;
    assert!(
        request(&settings, &[identity], |_, _| {
            prompted = true;
            Choice::Deny
        })
        .is_none()
    );
    assert!(prompted);
}

#[test]
fn plugin_trust_cancelled_ara_submission_or_late_result_never_persists() {
    check_abandoned_remember(|permit, _| {
        assert!(
            permit
                .submit(|| Err::<(), _>("ARA launch cancelled.".into()))
                .is_err()
        );
    });
    check_abandoned_remember(|permit, _| drop(permit.submit(|| Ok(())).unwrap()));
}
