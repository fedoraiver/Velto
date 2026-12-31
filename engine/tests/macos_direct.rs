//! Exercise the production history path. Unit tests use a private draft-store fixture.
#![cfg(target_os = "macos")]

use serde_json::{Value, json};
use std::{
    fs,
    net::{Ipv4Addr, TcpListener},
    os::unix::fs::{DirBuilderExt, symlink},
    path::Path,
    process::{Child, Command},
    thread,
    time::{Duration, Instant},
};
use velto_protocol::Client;

struct Engine(Child);

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn open(home: &Path, package: &Path) -> (Engine, Client, Value) {
    let probe = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = probe.local_addr().unwrap().port();
    drop(probe);
    let mut engine = Engine(
        Command::new(env!("CARGO_BIN_EXE_velto-engine"))
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", home)
            .env("TMPDIR", home)
            .current_dir(home)
            .arg(package)
            .args([
                "--port",
                &port.to_string(),
                "--settings",
                "prefs/settings.json",
            ])
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        assert!(engine.0.try_wait().unwrap().is_none());
        if let Ok(mut client) = Client::connect(port) {
            let current = request(&mut client, json!({"op":"get"}));
            assert_eq!(current["package"]["path"], package.to_str().unwrap());
            return (engine, client, current);
        }
        assert!(Instant::now() < deadline, "Engine startup timed out");
        thread::sleep(Duration::from_millis(20));
    }
}

fn request(client: &mut Client, command: Value) -> Value {
    let mut reply = client.request(command).unwrap();
    assert_eq!(reply["ok"], true, "{reply}");
    reply["result"].take()
}

#[test]
fn direct_save_publishes_history_and_reopens_without_managed_drafts() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let home = base.join("home");
    fs::DirBuilder::new().mode(0o700).create(&home).unwrap();
    let package = base.join("Test copy.veltopack");
    let original = include_bytes!("../../assets/templates/Sketch.veltopack");
    fs::write(&package, original).unwrap();
    let commit = {
        let (_engine, mut client, current) = open(&home, &package);
        let edit = request(
            &mut client,
            json!({"op":"set_tempo","revision":current["revision"],"tempo":123}),
        );
        let save = json!({"op":"save_package","revision":edit["revision"]});
        let library = home.join("Library");
        symlink(&base, &library).unwrap();
        let rejected = client.request(save.clone()).unwrap();
        assert_eq!(rejected["ok"], false);
        assert!(!base.join("Application Support").exists());
        assert_eq!(fs::read(&package).unwrap(), original);
        fs::remove_file(library).unwrap();
        let saved = request(&mut client, save);
        assert_eq!(saved["saved"], true);
        saved["commit"].as_str().unwrap().to_owned()
    };
    let (_engine, mut client, current) = open(&home, &package);
    assert_eq!(current["document"]["project"]["tempo"], 123.0);
    assert_eq!(current["package"]["dirty"], false);
    let history = request(&mut client, json!({"op":"list_commits"}));
    assert_eq!(history["head"], commit);
    let root = home.join("Library/Application Support/Velto");
    assert!(root.join("Versions").is_dir());
    assert!(!root.join("Drafts.v1").exists());
}
