//! Exercise the actual worker dispatch before any settings, module or device access.
#![cfg(all(target_os = "macos", target_arch = "aarch64"))]

#[test]
fn macos_worker_modes_require_a_parent_before_reading_a_request() {
    for flag in ["--plugin-host", "--plugin-probe"] {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_velto-engine"))
            .env_clear()
            .arg(flag)
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        assert_eq!(
            String::from_utf8(output.stderr).unwrap().trim(),
            "Missing plug-in worker owner"
        );
    }
}
