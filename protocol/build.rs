use chrono::{SecondsFormat, Utc};
use std::{path::Path, process::Command};

fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8(output.stdout).ok()?.trim().to_owned())
}

// Ask Git for each path since linked worktrees share refs but have their own HEAD.
fn watch_git_path(name: &str) -> bool {
    if let Some(path) = git(&["rev-parse", "--git-path", name])
        && Path::new(&path).exists()
    {
        println!("cargo:rerun-if-changed={path}");
        return true;
    }
    false
}

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        cc::Build::new()
            .file("src/manager/connection.c")
            .compile("velto_connection");
    }
    // One Cargo build unit supplies all four binaries. Watch their inputs even
    // when only one binary is requested, without observing target/ or runtime files.
    for path in [
        "Cargo.toml",
        "Cargo.lock",
        "protocol/build.rs",
        "ui/build.rs",
        "assets",
        "tools/velto_sdk/__init__.py",
        "tools/velto_sdk/worker.py",
    ] {
        println!("cargo:rerun-if-changed=../{path}");
    }
    for package in ["protocol", "local", "manager", "engine", "ui", "cli"] {
        println!("cargo:rerun-if-changed=../{package}/Cargo.toml");
        println!("cargo:rerun-if-changed=../{package}/src");
    }

    watch_git_path("HEAD");
    if let Some(branch) = git(&["symbolic-ref", "-q", "HEAD"])
        && !watch_git_path(&branch)
        && !watch_git_path(&format!("logs/{branch}"))
    {
        // Without a reflog, watch for a packed branch gaining a loose ref.
        // Watching a missing file would make every invocation rebuild.
        watch_git_path("packed-refs");
        watch_git_path("refs/heads");
    }
    let commit = git(&["rev-parse", "--short", "HEAD"]).unwrap_or_else(|| "unknown".into());
    let now = Utc::now();
    println!("cargo:rustc-env=VELTO_COMMIT={commit}");
    println!(
        "cargo:rustc-env=VELTO_BUILT_AT={}",
        now.to_rfc3339_opts(SecondsFormat::Secs, true)
    );
    println!(
        "cargo:rustc-env=VELTO_BUILD_ID={commit}-{}",
        now.format("%Y%m%d%H%M%S%f")
    );
}
