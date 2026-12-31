//! Session discovery has a short-lived JSON client and one per-user server.
#[cfg(any(all(windows, target_arch = "x86_64"), target_os = "macos"))]
mod manager;
use velto_protocol as model;

fn main() -> Result<(), String> {
    let mut args = std::env::args_os().skip(1);
    let mode = args.next();
    if args.next().is_none() {
        match mode.as_deref().and_then(|s| s.to_str()) {
            Some("--build-info") => {
                println!("{}", model::build_info());
                return Ok(());
            }
            #[cfg(any(all(windows, target_arch = "x86_64"), target_os = "macos"))]
            Some("--serve") => return manager::run(),
            #[cfg(any(all(windows, target_arch = "x86_64"), target_os = "macos"))]
            Some("--request") => return manager::request(),
            #[cfg(not(any(all(windows, target_arch = "x86_64"), target_os = "macos")))]
            Some("--request" | "--serve") => {
                return Err("Velto Manager requires Windows x64 or macOS.".into());
            }
            _ => (),
        }
    }
    Err("Usage: velto-manager --request | --serve | --build-info".into())
}
