use super::handoff::Choice;
use crate::sessions;
use serde_json::Value;
use std::path::Path;
use velto_protocol::manager;

const MISMATCH: &str = "The Manager did not confirm a desktop for the selected project.";

/// The shared client verifies the sibling build, session ID, endpoint, reuse
/// flag and exclusive creation. Also require the requested desktop and package.
pub(super) fn open(
    choice: Choice,
    send: impl FnOnce(Value) -> Result<Value, String>,
    same_file: impl FnOnce(&Path, &Path) -> bool,
) -> Result<String, String> {
    let path = choice
        .path
        .to_str()
        .ok_or("Expected a UTF-8 project path.")?;
    if path.trim() != path || path.chars().any(char::is_control) {
        return Err("Enter an absolute project path.".into());
    }
    let request = sessions::open_request("", path, choice.create, &[])?;
    let selected = request["project"]
        .as_str()
        .filter(|s| manager::is_package_path(s))
        .ok_or("Enter an absolute project path.")?
        .to_owned();
    let result = send(request)?;
    let actual = result["project"]
        .as_str()
        .filter(|s| manager::is_package_path(s))
        .ok_or(MISMATCH)?;
    #[cfg(target_os = "macos")]
    if !result["desktop_pid"]
        .as_u64()
        .is_some_and(|pid| (1..=u32::MAX as u64).contains(&pid))
        || result["desktop_pid"] == result["pid"]
    {
        return Err(MISMATCH.into());
    }
    if result["desktop"] != true || !same_file(Path::new(&selected), Path::new(actual)) {
        return Err(MISMATCH.into());
    }
    Ok(selected)
}

#[cfg(windows)]
fn same_project(selected: &Path, actual: &Path) -> bool {
    use std::{fs::File, os::windows::io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ID_INFO, FileIdInfo, GetFileInformationByHandleEx,
    };

    // The Manager returns canonical paths and may reuse a session opened
    // through a different hard link. Never match just the display name.
    if selected == actual || selected.canonicalize().is_ok_and(|p| p == actual) {
        return true;
    }
    let identity = |path: &Path| {
        let file = File::open(path).ok()?;
        let mut id = FILE_ID_INFO::default();
        // SAFETY: The handle stays live and the output matches FileIdInfo.
        let ok = unsafe {
            GetFileInformationByHandleEx(
                file.as_raw_handle(),
                FileIdInfo,
                (&raw mut id).cast(),
                size_of::<FILE_ID_INFO>() as u32,
            )
        };
        (ok != 0).then_some((id.VolumeSerialNumber, id.FileId.Identifier))
    };
    matches!((identity(selected), identity(actual)), (Some(a), Some(b)) if a == b)
}

#[cfg(target_os = "macos")]
use velto_local::project_lock::same_project;

#[cfg(any(windows, target_os = "macos"))]
pub(super) fn submit(
    choice: Choice,
    ctx: egui::Context,
) -> Result<std::sync::mpsc::Receiver<Result<(), String>>, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("start-page".into())
        .spawn(move || {
            let result = open(choice, manager::request, same_project).map(|project| {
                let _ = super::local::remember(&project);
            });
            let _ = tx.send(result);
            ctx.request_repaint();
        })
        .map_err(|e| e.to_string())?;
    Ok(rx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::path::PathBuf;

    fn project() -> PathBuf {
        PathBuf::from(if cfg!(windows) { "C:/Test" } else { "/Test" }).join("Tune.veltopack")
    }

    #[test]
    fn create_and_open_use_one_public_request_without_grants() {
        for create in [true, false] {
            let path = if create {
                project().with_extension("")
            } else {
                project()
            };
            let mut expected = json!({"op":"open_session","project":project(),"desktop":true});
            if create {
                expected["create"] = json!(true);
            }
            let selected = open(
                Choice { path, create },
                |request| {
                    assert_eq!(request, expected);
                    Ok(json!({
                        "session_id":"s_test", "pid":42, "port":50001,
                        "build":velto_protocol::build_info(), "desktop":true,"desktop_pid":43,
                        "project":project(), "reused":!create
                    }))
                },
                |a, b| a == b,
            )
            .unwrap();
            assert_eq!(Path::new(&selected), project());
        }
    }

    #[test]
    fn invalid_selections_and_unconfirmed_desktops_stay_on_the_page() {
        for path in [
            PathBuf::from("relative.veltopack"),
            project().with_extension("velto"),
            project().with_file_name("Tune.veltopack "),
            project().with_file_name("Tune\ncopy.veltopack"),
        ] {
            assert!(
                open(
                    Choice {
                        path,
                        create: false
                    },
                    |_| panic!(),
                    |_, _| panic!()
                )
                .is_err()
            );
        }
        let choice = Choice {
            path: project(),
            create: false,
        };
        for reply in [
            Err("build mismatch".into()),
            Ok(json!({"project":project()})),
            Ok(json!({"project":project(),"desktop":false})),
            Ok(json!({"desktop":true,"project":project().with_file_name("Other.veltopack")})),
            Ok(json!({"desktop":true,"project":"relative.veltopack"})),
        ] {
            assert!(open(choice.clone(), |_| reply, |a, b| a == b).is_err());
        }
    }
}
