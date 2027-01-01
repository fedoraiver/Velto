//! No processes, sockets, registry writes or project I/O.
use super::*;
use OpenMode::{ClaimOwner, Create, Open};
use std::cell::{Cell, RefCell};

#[derive(Default)]
struct Mock {
    launches: RefCell<Vec<OpenMode>>,
    create_collision: Cell<bool>,
    claim: RefCell<Option<Result<Value>>>,
    calls: RefCell<Vec<Action>>,
    saved: RefCell<Vec<u8>>,
    exited: Cell<Option<u32>>,
    stale: Cell<bool>,
    fail_save: Cell<bool>,
    busy: Cell<bool>,
    raced: Cell<bool>,
    #[cfg(target_os = "macos")]
    sensitive: bool,
    #[cfg(target_os = "macos")]
    activations: RefCell<Vec<(u32, u32, bool)>>,
    #[cfg(target_os = "macos")]
    unconfirmed: Cell<bool>,
}

impl Backend for Mock {
    #[cfg(target_os = "macos")]
    fn case_sensitive(&self, _parent: &Path) -> bool {
        self.sensitive
    }
    fn same_project(&self, a: &Path, b: &Path) -> bool {
        a == b || (a == score() && b == music("Hardlink.veltopack"))
    }

    fn gone(&self, entry: &Registration) -> bool {
        Some(entry.endpoint.pid) == self.exited.get()
    }

    fn save(&self, entries: &[Registration]) -> Result<()> {
        if self.fail_save.get() {
            return Err(Error::new("manager_io", "Cannot save."));
        }
        *self.saved.borrow_mut() = serde_json::to_vec(entries).unwrap();
        Ok(())
    }

    fn launch(
        &self,
        project: &Path,
        settings: Option<&Path>,
        mode: OpenMode,
        media_dirs: &[PathBuf],
    ) -> Result<Registration> {
        self.launches.borrow_mut().push(mode);
        let pid = self.launches.borrow().len() as u32;
        if mode != Open && self.create_collision.get() {
            return Err(Error::new("open_failed", "The destination already exists."));
        }
        Ok(Registration {
            endpoint: Endpoint {
                session_id: format!("s_{pid}"),
                project: project.into(),
                pid,
                port: 52000 + pid as u16,
                build: crate::model::build_info(),
            },
            created: 123,
            settings: settings.map(Path::to_owned),
            media_dirs: media_dirs.to_vec(),
            token: "b".repeat(64),
        })
    }

    #[cfg(target_os = "macos")]
    fn confirm_desktop(&self, engine: u32, desktop: u32, saved_as: bool) -> Result<()> {
        self.activations
            .borrow_mut()
            .push((engine, desktop, saved_as));
        if self.unconfirmed.get() {
            return Err(Error::new("desktop_unconfirmed", "No window."));
        }
        Ok(())
    }

    fn control(&self, entry: &Registration, action: Action) -> Result<Value> {
        self.calls.borrow_mut().push(action);
        if action == Action::ClaimOwner {
            return self
                .claim
                .borrow_mut()
                .take()
                .expect("Unexpected owner claim");
        }
        if action == Action::Close && self.raced.get() {
            return Err(Error::new("busy", "A client just joined."));
        }
        let mut row = json!(entry.endpoint);
        row["project_id"] = json!("created_project");
        if action == Action::Show {
            row["desktop_pid"] = json!(121);
        }
        row["desktop"] = json!(action == Action::Show);
        row["idle"] = json!(!self.busy.get());
        row["active"] = json!(self.busy.get());
        row["participants"] = json!(u64::from(self.busy.get()));
        row["token"] = json!(entry.token);
        row["credential"] = json!("private_status_field");
        if self.stale.get() {
            row["session_id"] = json!("s_replaced");
        }
        Ok(row)
    }
}

fn directory() -> Directory<Mock> {
    Directory {
        backend: Mock::default(),
        entries: Vec::new(),
        dirty: false,
    }
}

fn music(name: &str) -> PathBuf {
    Path::new(if cfg!(windows) { "C:/Music" } else { "/Music" }).join(name)
}

pub(super) fn score() -> PathBuf {
    music("Score.veltopack")
}

fn claim_score(manager: &mut Directory<Mock>) -> Result<Value> {
    manager.open(score(), false, ClaimOwner, None, vec![], None)
}

#[test]
fn serial_open_reuses_one_engine_and_never_publishes_secrets() {
    let mut manager = directory();
    let first = manager
        .open(score(), false, Create, None, vec![], None)
        .unwrap();
    let again = manager
        .open(score(), true, Open, None, vec![], None)
        .unwrap();
    let other = manager
        .open(music("Other.veltopack"), false, Open, None, vec![], None)
        .unwrap();
    assert_eq!(first["session_id"], again["session_id"]);
    assert_eq!(first["reused"], false);
    assert_eq!(again["reused"], true);
    assert_eq!(again["desktop"], true);
    assert_ne!(first["port"], other["port"]);
    assert_eq!(*manager.backend.launches.borrow(), [Create, Open]);
    assert_eq!(
        *manager.backend.calls.borrow(),
        [
            Action::Status,
            Action::ValidatePackage,
            Action::Status,
            Action::Show,
            Action::Status
        ]
    );
    let list = manager.handle(Request::ListSessions {}).unwrap();
    assert_eq!(list["sessions"].as_array().unwrap().len(), 2);
    for value in [first, again, other, list] {
        assert!(!value.to_string().contains(&"b".repeat(64)));
        assert!(!value.to_string().contains("token"));
        assert!(!value.to_string().contains("credential"));
    }
}

#[test]
fn claim_owner_requires_explicit_headless_creation() {
    let mut manager = directory();
    let request = json!({
        "op":"open_session","project":score(),"desktop":false,"create":true,"claim_owner":true
    });
    let parsed: Request = serde_json::from_value(request.clone()).unwrap();
    assert_eq!(serde_json::to_value(parsed).unwrap()["claim_owner"], true);
    assert_eq!(OpenMode::from_flags(false, true, true).unwrap(), ClaimOwner);
    let mut ordinary = request.clone();
    ordinary.as_object_mut().unwrap().remove("claim_owner");
    let parsed: Request = serde_json::from_value(ordinary).unwrap();
    assert!(matches!(
        parsed,
        Request::OpenSession {
            claim_owner: false,
            ..
        }
    ));
    for (field, value) in [("create", json!(false)), ("desktop", json!(true))] {
        let mut invalid = request.clone();
        invalid[field] = value;
        let parsed = serde_json::from_value(invalid).unwrap();
        assert_eq!(manager.handle(parsed).unwrap_err().code, "bad_request");
    }
    let mut missing_create = request;
    missing_create.as_object_mut().unwrap().remove("create");
    let parsed = serde_json::from_value(missing_create).unwrap();
    assert_eq!(manager.handle(parsed).unwrap_err().code, "bad_request");
    assert!(manager.backend.launches.borrow().is_empty());
    assert!(manager.backend.calls.borrow().is_empty());
}

#[test]
fn only_the_creator_reply_receives_the_owner_credential() {
    let mut manager = directory();
    let credential = "09abcdef".repeat(8);
    manager.backend.claim.replace(Some(Ok(json!({
        "credential":credential, "token":"private", "extra":true, "reused":true
    }))));
    let created = claim_score(&mut manager).unwrap();
    assert_eq!(created["credential"], credential);
    assert_eq!(created["reused"], false);
    assert_eq!(created["desktop"], false);
    assert!(created.get("token").is_none() && created.get("extra").is_none());
    assert_eq!(*manager.backend.launches.borrow(), [ClaimOwner]);
    assert_eq!(
        *manager.backend.calls.borrow(),
        [Action::Status, Action::ClaimOwner]
    );

    let saved: Value = serde_json::from_slice(&manager.backend.saved.borrow()).unwrap();
    let list = manager.handle(Request::ListSessions {}).unwrap();
    let reused = manager
        .open(score(), false, Open, None, vec![], None)
        .unwrap();
    assert_eq!(reused["reused"], true);
    let shown = manager
        .handle(Request::ShowSession {
            session_id: "s_1".into(),
        })
        .unwrap();
    for value in [saved, list, reused, shown] {
        let text = value.to_string();
        assert!(!text.contains("credential") && !text.contains(&credential));
    }
    assert_eq!(*manager.backend.launches.borrow(), [ClaimOwner]);
}

#[test]
fn all_open_modes_require_an_external_package_path() {
    check_package_path(&score()).unwrap();
    #[cfg(windows)]
    check_package_path(Path::new(r"\\?\C:\Music\Score.VELTOPACK")).unwrap();
    let mut manager = directory();
    for project in [
        PathBuf::from("relative.veltopack"),
        music("Score.velto"),
        music("Other.txt"),
        music("Other:Score.veltopack"),
        music("../Score.veltopack"),
        music("Score.veltopack.workspace/files/project.velto"),
        music("Score.VELTOPACK.WORKSPACE/files/Nested.veltopack"),
    ] {
        for (create, claim_owner) in [(false, false), (true, false), (true, true)] {
            let request = serde_json::from_value(json!({
                "op":"open_session", "project":project, "desktop":false,
                "create":create, "claim_owner":claim_owner
            }))
            .unwrap();
            assert_eq!(manager.handle(request).unwrap_err().code, "bad_request");
        }
    }
    assert!(manager.backend.launches.borrow().is_empty());
    assert!(manager.backend.calls.borrow().is_empty());
}

#[test]
fn desktop_creation_shows_the_new_package_without_claiming_ownership() {
    let mut manager = directory();
    let mode = OpenMode::from_flags(true, true, false).unwrap();
    let created = manager
        .open(score(), true, mode, None, vec![], None)
        .unwrap();
    assert_eq!(created["project"], json!(score()));
    assert_eq!(created["desktop"], true);
    assert_eq!(created["reused"], false);
    assert!(created.get("credential").is_none());
    assert_eq!(*manager.backend.launches.borrow(), [Create]);
    assert_eq!(
        *manager.backend.calls.borrow(),
        [Action::Status, Action::Show]
    );
}

#[test]
fn package_creation_never_reuses_a_live_registration_or_retries_a_collision() {
    for (desktop, mode) in [(true, Create), (false, Create), (false, ClaimOwner)] {
        let mut manager = directory();
        manager
            .open(score(), false, Open, None, vec![], None)
            .unwrap();
        manager.backend.calls.borrow_mut().clear();
        for target in [
            score(),
            music("Hardlink.veltopack"),
            music("SCORE.veltopack"),
        ] {
            assert_eq!(
                manager
                    .open(target, desktop, mode, None, vec![], None)
                    .unwrap_err()
                    .code,
                "already_exists"
            );
        }
        assert_eq!(*manager.backend.launches.borrow(), [Open]);
        assert!(manager.backend.calls.borrow().is_empty());

        let mut manager = directory();
        manager.backend.create_collision.set(true);
        assert_eq!(
            manager
                .open(score(), desktop, mode, None, vec![], None)
                .unwrap_err()
                .code,
            "open_failed"
        );
        assert_eq!(*manager.backend.launches.borrow(), [mode]);
        assert!(manager.entries.is_empty());
        assert!(manager.backend.saved.borrow().is_empty());
        assert!(manager.backend.calls.borrow().is_empty());
    }
}

#[test]
fn owner_claim_requires_exclusive_creation_registration_and_verified_status() {
    let mut manager = directory();
    manager.backend.fail_save.set(true);
    assert_eq!(claim_score(&mut manager).unwrap_err().code, "manager_io");
    assert!(manager.backend.calls.borrow().is_empty());
    manager.backend.fail_save.set(false);
    manager.handle(Request::ListSessions {}).unwrap();
    assert_eq!(*manager.backend.calls.borrow(), [Action::Status]);

    let mut manager = directory();
    manager.backend.stale.set(true);
    assert_eq!(claim_score(&mut manager).unwrap_err().code, "stale_session");
    assert_eq!(*manager.backend.calls.borrow(), [Action::Status]);
}

#[test]
fn invalid_or_lost_owner_replies_are_private_and_never_retried() {
    for claim in [
        Ok(json!({})),
        Ok(json!({"credential":5})),
        Ok(json!({"credential":"a".repeat(63)})),
        Ok(json!({"credential":"A".repeat(64)})),
        Ok(json!({"credential":"g".repeat(64)})),
        Ok(json!({"credential":"b".repeat(64)})), // The control token.
        Err(Error::new("private_code", "private_message")),
    ] {
        let mut manager = directory();
        manager.backend.claim.replace(Some(claim));
        let error = claim_score(&mut manager).unwrap_err();
        assert_eq!(error.code, "claim_failed");
        assert!(!error.message.contains("private"));
        assert_eq!(
            claim_score(&mut manager).unwrap_err().code,
            "already_exists"
        );
        let again = manager
            .open(score(), false, Open, None, vec![], None)
            .unwrap();
        assert!(again.get("credential").is_none());
        assert_eq!(
            *manager.backend.calls.borrow(),
            [
                Action::Status,
                Action::ClaimOwner,
                Action::ValidatePackage,
                Action::Status
            ]
        );
    }
}

#[test]
fn hard_links_reuse_only_with_identical_media_approvals() {
    let mut manager = directory();
    let alias = music("Hardlink.veltopack");
    let roots = vec![music("Recordings")];
    let first = manager
        .open(score(), false, Open, None, roots.clone(), None)
        .unwrap();
    let reused = manager
        .open(alias.clone(), false, Open, None, roots, None)
        .unwrap();
    assert_eq!(first["reused"], false);
    let mut expected = first;
    expected["reused"] = true.into();
    assert_eq!(reused, expected);
    for changed in [vec![], vec![music("Other")]] {
        assert_eq!(
            manager
                .open(alias.clone(), true, Open, None, changed, None)
                .unwrap_err()
                .code,
            "permissions_mismatch"
        );
    }
    assert_eq!(*manager.backend.launches.borrow(), [Open]);
    assert!(!manager.backend.calls.borrow().contains(&Action::Show));
    assert!(media_roots(vec!["relative".into()]).is_err());
}

#[test]
fn private_or_source_registrations_are_never_listed_or_shown() {
    for project in [
        music("Score.velto"),
        music("Score.veltopack.workspace/files/Other.veltopack"),
    ] {
        let mut manager = directory();
        let mut entry = manager.backend.launch(&score(), None, Open, &[]).unwrap();
        entry.endpoint.project = project;
        manager.entries.push(entry);
        assert_eq!(
            manager.handle(Request::ListSessions {}).unwrap()["sessions"],
            json!([])
        );
        assert_eq!(
            manager
                .handle(Request::ShowSession {
                    session_id: "s_1".into()
                })
                .unwrap_err()
                .code,
            "stale_session"
        );
        assert!(manager.backend.calls.borrow().is_empty());
    }
}

#[test]
fn restart_recovers_only_confirmed_engines_and_rechecks_settings() {
    let mut original = directory();
    let path = music("isolated.json");
    original
        .open(score(), false, Open, Some(path.clone()), vec![], None)
        .unwrap();
    let mut manager = directory();
    manager.entries = serde_json::from_slice(&original.backend.saved.borrow()).unwrap();
    assert_eq!(
        manager
            .open(score(), false, Open, Some(path), vec![], None)
            .unwrap()["pid"],
        1
    );
    assert!(manager.backend.launches.borrow().is_empty());
    assert_eq!(
        manager
            .open(
                score(),
                false,
                Open,
                Some(music("Other.json")),
                vec![],
                None
            )
            .unwrap_err()
            .code,
        "settings_mismatch"
    );
    manager.backend.exited.set(Some(1));
    assert_eq!(
        manager.handle(Request::ListSessions {}).unwrap()["sessions"],
        json!([])
    );
    assert_eq!(
        manager
            .handle(Request::ShowSession {
                session_id: "s_1".into()
            })
            .unwrap_err()
            .code,
        "not_found"
    );
    assert_eq!(&*manager.backend.saved.borrow(), b"[]");
}

#[test]
fn mismatched_identity_never_triggers_show_close_or_replacement() {
    let mut manager = directory();
    manager
        .open(score(), false, Open, None, vec![], None)
        .unwrap();
    manager.backend.calls.borrow_mut().clear();
    manager.backend.stale.set(true);
    assert!(
        manager
            .open(score(), true, Open, None, vec![], None)
            .is_err()
    );
    assert!(
        manager
            .handle(Request::CloseSession {
                session_id: "s_1".into()
            })
            .is_err()
    );
    assert_eq!(
        manager.handle(Request::ListSessions {}).unwrap()["sessions"],
        json!([])
    );
    assert_eq!(*manager.backend.launches.borrow(), [Open]);
    assert_eq!(
        *manager.backend.calls.borrow(),
        [Action::ValidatePackage, Action::Status, Action::Status]
    );
    manager.entries[0].endpoint.build["built_at"] = json!("different");
    manager.backend.stale.set(false);
    assert_eq!(
        manager
            .open(score(), true, Open, None, vec![], None)
            .unwrap_err()
            .code,
        "build_mismatch"
    );
    assert_eq!(manager.backend.calls.borrow().len(), 3);
}

#[test]
fn close_requires_idle_and_a_fresh_engine_decision() {
    let mut manager = directory();
    manager
        .open(score(), false, Open, None, vec![], None)
        .unwrap();
    let close = || Request::CloseSession {
        session_id: "s_1".into(),
    };
    manager.backend.busy.set(true);
    assert_eq!(manager.handle(close()).unwrap_err().code, "busy");
    assert!(!manager.backend.calls.borrow().contains(&Action::Close));
    manager.backend.busy.set(false);
    manager.backend.raced.set(true);
    assert_eq!(manager.handle(close()).unwrap_err().code, "busy");
    manager.backend.raced.set(false);
    assert_eq!(manager.handle(close()).unwrap()["closing"], true);
    assert_eq!(manager.entries.len(), 1);
}

#[test]
fn a_failed_registration_cannot_escape_through_the_next_request() {
    let mut manager = directory();
    manager.backend.fail_save.set(true);
    assert!(
        manager
            .open(score(), true, Open, None, vec![], None)
            .is_err()
    );
    assert!(manager.handle(Request::ListSessions {}).is_err());
    assert!(manager.backend.calls.borrow().is_empty());
    manager.backend.fail_save.set(false);
    assert_eq!(
        manager.handle(Request::ListSessions {}).unwrap()["sessions"][0]["pid"],
        1
    );
    assert_eq!(*manager.backend.launches.borrow(), [Open]);
}

#[test]
fn public_requests_cannot_supply_launch_permissions_endpoints_or_force() {
    for request in [
        json!({"op":"open_session","project":score(),"desktop":false,"port":1234}),
        json!({"op":"open_session","project":score(),"desktop":true,"actions":"unsafe"}),
        json!({"op":"open_session","project":score(),"desktop":false,"claim_owner":"true"}),
        json!({"op":"open_session","project":score(),"desktop":false,"credential":"x"}),
        json!({"op":"show_session","session_id":"s_1","claim_owner":true}),
        json!({"op":"manage_session","action":"claim_owner","session_id":"s_1","token":"x"}),
        json!({"op":"close_session","session_id":"s_1","force":true}),
        json!({"op":"manage_session","action":"status","session_id":"s_1","token":"x"}),
        json!({"op":"list_sessions","token":"x"}),
    ] {
        assert!(serde_json::from_value::<Request>(request).is_err());
    }
    let mut manager = directory();
    let request: Request = serde_json::from_value(json!({
        "op":"open_session","project":score(),"desktop":false,"settings":"relative.json"
    }))
    .unwrap();
    assert!(manager.handle(request).is_err());
    assert!(manager.backend.launches.borrow().is_empty());
}

#[test]
fn saved_as_checks_identity_before_showing_the_new_or_reused_desktop() {
    let mut manager = directory();
    let mismatch = manager
        .open(score(), true, Open, None, vec![], Some("replaced"))
        .unwrap_err();
    assert_eq!(mismatch.code, "project_mismatch");
    assert_eq!(*manager.backend.calls.borrow(), [Action::Status]);
    let opened = manager
        .open(score(), true, Open, None, vec![], Some("created_project"))
        .unwrap();
    assert_eq!(opened["project_id"], "created_project");
    assert_eq!(opened["desktop_pid"], 121);
    assert_ne!(opened["desktop_pid"], opened["pid"]);
    assert_eq!(opened["reused"], true);
}

#[cfg(target_os = "macos")]
#[test]
fn failed_desktop_handoff_keeps_the_registered_engine_and_never_creates_twice() {
    let mut manager = directory();
    manager.backend.unconfirmed.set(true);
    let failed = manager
        .open(score(), true, Create, None, vec![], None)
        .unwrap_err();
    assert_eq!(failed.code, "desktop_unconfirmed");
    assert_eq!(manager.entries.len(), 1);
    assert!(!manager.dirty);
    manager.backend.unconfirmed.set(false);
    let opened = manager
        .open(score(), true, Open, None, vec![], Some("created_project"))
        .unwrap();
    assert_eq!(opened["reused"], true);
    assert_eq!(*manager.backend.launches.borrow(), [Create]);
    assert_eq!(
        *manager.backend.activations.borrow(),
        [(1, 121, false), (1, 121, true)]
    );
}

#[cfg(target_os = "macos")]
#[test]
fn macos_creation_respects_the_volume_and_existing_object_identity() {
    let mut manager = directory();
    manager.backend.sensitive = true;
    manager
        .open(score(), false, Open, None, vec![], None)
        .unwrap();
    for path in [score(), music("Hardlink.veltopack")] {
        assert_eq!(
            manager
                .open(path, false, Create, None, vec![], None)
                .unwrap_err()
                .code,
            "already_exists"
        );
    }
    let created = manager
        .open(music("SCORE.veltopack"), false, Create, None, vec![], None)
        .unwrap();
    assert_eq!(created["reused"], false);
    assert_eq!(*manager.backend.launches.borrow(), [Open, Create]);
}
