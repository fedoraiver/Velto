//! No processes, sockets, registry writes or project I/O.
use super::*;
use std::cell::{Cell, RefCell};

#[derive(Default)]
struct Mock {
    launches: Cell<u32>,
    creates: Cell<u32>,
    calls: RefCell<Vec<Action>>,
    saved: RefCell<Vec<u8>>,
    exited: Cell<Option<u32>>,
    stale: Cell<bool>,
    fail_save: Cell<bool>,
    busy: Cell<bool>,
    raced: Cell<bool>,
}

impl Backend for Mock {
    fn same_project(&self, a: &Path, b: &Path) -> bool {
        a == b || (a == score() && b == Path::new(r"C:\Music\Hardlink.velto"))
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
        create: bool,
        media_dirs: &[PathBuf],
    ) -> Result<Registration> {
        let pid = self.launches.get() + 1;
        self.launches.set(pid);
        if create {
            self.creates.set(self.creates.get() + 1);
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
            token: "private_credential".into(),
        })
    }

    fn control(&self, entry: &Registration, action: Action) -> Result<Value> {
        self.calls.borrow_mut().push(action);
        if action == Action::Close && self.raced.get() {
            return Err(Error::new("busy", "A client just joined."));
        }
        let mut row = json!(entry.endpoint);
        row["desktop"] = json!(action == Action::Show);
        row["idle"] = json!(!self.busy.get());
        row["active"] = json!(self.busy.get());
        row["participants"] = json!(u64::from(self.busy.get()));
        row["token"] = json!(entry.token);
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

fn score() -> PathBuf {
    r"C:\Music\Score.velto".into()
}

#[test]
fn serial_open_reuses_one_engine_and_never_publishes_secrets() {
    let mut manager = directory();
    let first = manager.open(score(), false, true, None, vec![]).unwrap();
    let again = manager.open(score(), true, true, None, vec![]).unwrap();
    let other = manager
        .open(
            r"C:\Music\Other.veltopack".into(),
            false,
            false,
            None,
            vec![],
        )
        .unwrap();
    assert_eq!(first["session_id"], again["session_id"]);
    assert_eq!(first["reused"], false);
    assert_eq!(again["reused"], true);
    assert_eq!(again["desktop"], true);
    assert_ne!(first["port"], other["port"]);
    assert_eq!(manager.backend.launches.get(), 2);
    assert_eq!(manager.backend.creates.get(), 1);
    let list = manager.handle(Request::ListSessions {}).unwrap();
    assert_eq!(list["sessions"].as_array().unwrap().len(), 2);
    for value in [first, again, other, list] {
        assert!(!value.to_string().contains("private_credential"));
        assert!(!value.to_string().contains("token"));
    }
}

#[test]
fn hard_links_reuse_only_with_identical_media_approvals() {
    let mut manager = directory();
    let alias = PathBuf::from(r"C:\Music\Hardlink.velto");
    let roots = vec![PathBuf::from(r"D:\Recordings")];
    let first = manager
        .open(score(), false, false, None, roots.clone())
        .unwrap();
    let reused = manager
        .open(alias.clone(), false, false, None, roots)
        .unwrap();
    assert_eq!(first["reused"], false);
    let mut expected = first;
    expected["reused"] = true.into();
    assert_eq!(reused, expected);
    for changed in [vec![], vec![PathBuf::from(r"D:\Other")]] {
        assert_eq!(
            manager
                .open(alias.clone(), true, false, None, changed)
                .unwrap_err()
                .code,
            "permissions_mismatch"
        );
    }
    assert_eq!(manager.backend.launches.get(), 1);
    assert!(!manager.backend.calls.borrow().contains(&Action::Show));
    assert!(media_roots(vec!["relative".into()]).is_err());
}

#[test]
fn restart_recovers_only_confirmed_engines_and_rechecks_settings() {
    let mut original = directory();
    let path = PathBuf::from(r"C:\Music\isolated.json");
    original
        .open(score(), false, false, Some(path.clone()), vec![])
        .unwrap();
    let mut manager = directory();
    manager.entries = serde_json::from_slice(&original.backend.saved.borrow()).unwrap();
    assert_eq!(
        manager
            .open(score(), false, false, Some(path), vec![])
            .unwrap()["pid"],
        1
    );
    assert_eq!(manager.backend.launches.get(), 0);
    assert_eq!(
        manager
            .open(score(), false, false, Some(r"C:\Other.json".into()), vec![])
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
    manager.open(score(), false, false, None, vec![]).unwrap();
    manager.backend.calls.borrow_mut().clear();
    manager.backend.stale.set(true);
    assert!(manager.open(score(), true, false, None, vec![]).is_err());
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
    assert_eq!(manager.backend.launches.get(), 1);
    assert_eq!(*manager.backend.calls.borrow(), [Action::Status; 3]);
    manager.entries[0].endpoint.build["built_at"] = json!("different");
    manager.backend.stale.set(false);
    assert_eq!(
        manager
            .open(score(), true, false, None, vec![])
            .unwrap_err()
            .code,
        "build_mismatch"
    );
    assert_eq!(manager.backend.calls.borrow().len(), 3);
}

#[test]
fn close_requires_idle_and_a_fresh_engine_decision() {
    let mut manager = directory();
    manager.open(score(), false, false, None, vec![]).unwrap();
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
    assert!(manager.open(score(), true, false, None, vec![]).is_err());
    assert!(manager.handle(Request::ListSessions {}).is_err());
    assert!(manager.backend.calls.borrow().is_empty());
    manager.backend.fail_save.set(false);
    assert_eq!(
        manager.handle(Request::ListSessions {}).unwrap()["sessions"][0]["pid"],
        1
    );
    assert_eq!(manager.backend.launches.get(), 1);
}

#[test]
fn public_requests_cannot_supply_launch_permissions_endpoints_or_force() {
    for request in [
        json!({"op":"open_session","project":score(),"desktop":false,"port":1234}),
        json!({"op":"open_session","project":score(),"desktop":true,"actions":"unsafe"}),
        json!({"op":"close_session","session_id":"s_1","force":true}),
        json!({"op":"manage_session","action":"status","session_id":"s_1","token":"x"}),
        json!({"op":"list_sessions","token":"x"}),
    ] {
        assert!(serde_json::from_value::<Request>(request).is_err());
    }
    for path in ["relative.velto", r"C:\Music\Other.txt"] {
        assert!(project_path(Path::new(path), true).is_err());
    }
    let mut manager = directory();
    let request: Request = serde_json::from_value(json!({
        "op":"open_session","project":score(),"desktop":false,"settings":"relative.json"
    }))
    .unwrap();
    assert!(manager.handle(request).is_err());
    assert_eq!(manager.backend.launches.get(), 0);
}
