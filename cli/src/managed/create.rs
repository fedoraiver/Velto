//! Local MCP startup grants. No JSON request can add or change a root.
use super::error;
use serde_json::{Value, json};
use std::{
    fs, io,
    path::{Component, Path, PathBuf},
};

#[derive(Default)]
pub(crate) struct CreationRoots(Vec<PathBuf>);

impl CreationRoots {
    pub(crate) fn add(&mut self, directory: String) -> Result<(), String> {
        let path = Path::new(&directory);
        if !path.is_absolute() || !path.is_dir() {
            return Err("--allow-create-in requires an existing absolute directory.".into());
        }
        self.0.push(path.canonicalize().map_err(|e| e.to_string())?);
        Ok(())
    }

    pub(super) fn enabled(&self) -> bool {
        !self.0.is_empty()
    }

    pub(super) fn open(&self, request: Value, manage: impl FnOnce(Value) -> Value) -> Value {
        if request.get("settings").is_some() || request.get("media_dirs").is_some() {
            return error(
                "forbidden",
                "Only local management can specify settings or media_dirs.",
            );
        }
        if request["create"] != true && request["claim_owner"] != true {
            return manage(request);
        }
        self.create_with(request, |request| {
            #[cfg(windows)]
            let Ok(_guards) = pin_directories(Path::new(request["project"].as_str().unwrap())) else {
                return error("forbidden", "Cannot secure the approved project directory.");
            };
            manage(request)
        }, |parent| parent.canonicalize(), |file| {
            matches!(fs::symlink_metadata(file), Err(e) if e.kind() == io::ErrorKind::NotFound)
        })
    }

    fn create_with(
        &self,
        mut request: Value,
        manage: impl FnOnce(Value) -> Value,
        resolve: impl FnOnce(&Path) -> io::Result<PathBuf>,
        missing: impl FnOnce(&Path) -> bool,
    ) -> Value {
        if !self.enabled() {
            return error(
                "forbidden",
                "MCP project creation requires a local --allow-create-in directory.",
            );
        }
        if request["desktop"] != false
            || request["create"] != true
            || request["claim_owner"] != true
            || request.as_object().is_none_or(|fields| fields.len() != 5)
        {
            return error(
                "bad_request",
                "MCP creation takes only project, desktop:false, create:true and claim_owner:true.",
            );
        }
        let path = Path::new(request["project"].as_str().unwrap_or_default());
        let Some((parent, name)) = destination(path) else {
            return error(
                "bad_request",
                "Expected an absolute path to a new .veltopack file.",
            );
        };
        // Resolve junctions before the component-wise check. Pass the resolved
        // path to the manager, never the possibly redirected spelling.
        let Ok(parent) = resolve(parent) else {
            return error("forbidden", "Cannot resolve the project directory.");
        };
        if !self.0.iter().any(|root| parent.starts_with(root)) {
            return error("forbidden", "Project directory outside the approved roots.");
        }
        let target = parent.join(name);
        if !missing(&target) {
            return error("already_exists", "Creation requires a new package.");
        }
        let Some(target) = target.to_str() else {
            return error("bad_request", "Expected a UTF-8 project path.");
        };
        request["project"] = json!(target);
        // Only the manager can win exclusive creation. Never retry on failure.
        let reply = manage(request);
        if reply["ok"] == true
            && (reply["result"]["project"] != target
                || reply["result"]["reused"] != false
                || !velto_protocol::manager::valid_credential(&reply["result"]["credential"]))
        {
            return error(
                "session_mismatch",
                "Unexpected new project reply. Check list_sessions before retrying.",
            );
        }
        reply
    }
}

// Keep each resolved directory open through the manager exchange. Open from
// the volume down without following a replacement junction, and deny write
// and delete sharing so the path cannot be redirected after validation.
#[cfg(windows)]
fn pin_directories(file: &Path) -> io::Result<Vec<fs::File>> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    const FILE_SHARE_READ: u32 = 1;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    let parents: Vec<_> = file.ancestors().skip(1).collect();
    let mut guards = Vec::new();
    for directory in parents.into_iter().rev() {
        let handle = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(directory)?;
        let metadata = handle.metadata()?;
        if !metadata.is_dir() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        guards.push(handle);
    }
    Ok(guards)
}

fn destination(path: &Path) -> Option<(&Path, &str)> {
    let name = path.file_name()?.to_str()?;
    if !velto_protocol::manager::is_package_path(path.to_str()?)
        || path.components().any(|c| match c {
            Component::Normal(s) => s
                .to_str()
                .is_none_or(|s| s.contains([':', '\0', '\\', '/']) || s.ends_with(['.', ' '])),
            Component::ParentDir | Component::CurDir => true,
            _ => false,
        })
    {
        return None;
    }
    #[cfg(windows)]
    {
        use std::path::Prefix;
        if !matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)))
        {
            return None;
        }
        let stem = name.split('.').next()?.trim_end().to_ascii_uppercase();
        if matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        ) || stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|n| {
                matches!(
                    n,
                    "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
        {
            return None;
        }
    }
    Some((path.parent()?, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> PathBuf {
        PathBuf::from(if cfg!(windows) {
            r"C:\approved"
        } else {
            "/approved"
        })
    }

    fn claim(path: &Path) -> Value {
        json!({"op":"open_session","project":path,"desktop":false,"create":true,"claim_owner":true})
    }

    #[test]
    fn local_creation_roots_expose_only_creation_and_claim_flags() {
        let mut sessions = super::super::Sessions::for_mcp(CreationRoots(vec![root()]));
        let catalog = sessions.catalog();
        let open = catalog["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == "open_session")
            .unwrap();
        let schema = &open["inputSchema"];
        let fields = schema["properties"].as_object().unwrap();
        assert_eq!(schema["additionalProperties"], false);
        assert_eq!(fields.len(), 4);
        for key in ["project", "desktop", "create", "claim_owner"] {
            assert!(fields.contains_key(key));
        }
    }

    #[test]
    fn mcp_open_and_create_never_accept_local_settings_or_media_grants() {
        let existing =
            json!({"op":"open_session","project":root().join("Mix.veltopack"),"desktop":true});
        for roots in [CreationRoots::default(), CreationRoots(vec![root()])] {
            let response = roots.open(existing.clone(), |sent| {
                assert_eq!(sent, existing);
                json!({"ok":true})
            });
            assert_eq!(response["ok"], true);
            for request in [existing.clone(), claim(&root().join("New.veltopack"))] {
                for (key, value) in [
                    ("settings", json!(root().join("settings.json"))),
                    ("media_dirs", json!([root()])),
                    ("media_dirs", json!([])),
                    ("settings", Value::Null),
                ] {
                    let mut invalid = request.clone();
                    invalid[key] = value;
                    assert_eq!(roots.open(invalid, |_| panic!())["code"], "forbidden");
                }
            }
        }
    }

    #[test]
    fn creation_requires_local_roots_and_cannot_smuggle_more_grants() {
        let request = claim(&root().join("new.veltopack"));
        let denied = CreationRoots::default().open(request.clone(), |_| panic!());
        assert_eq!(denied["code"], "forbidden");
        let roots = CreationRoots(vec![root()]);
        for (field, value) in [
            ("desktop", json!(true)),
            ("claim_owner", json!(false)),
            ("create", json!(false)),
            ("allow_create_in", json!(root())),
            ("credential", json!("a".repeat(64))),
        ] {
            let mut invalid = request.clone();
            invalid[field] = value;
            assert_eq!(roots.open(invalid, |_| panic!())["code"], "bad_request");
        }
        for path in [
            PathBuf::from("relative.veltopack"),
            root().join("../outside.veltopack"),
            root().join("x:stream.veltopack"),
            root().join("bad. /x.veltopack"),
            root().join("project.velto"),
            root().join("new.veltopack/"),
        ] {
            assert!(destination(&path).is_none());
        }
        #[cfg(windows)]
        for name in [
            r"C:\approved\NUL.veltopack",
            r"\\?\C:\approved\x.veltopack",
            r"\\host\share\x.veltopack",
        ] {
            assert!(destination(Path::new(name)).is_none());
        }
    }

    #[test]
    fn resolved_parent_must_stay_inside_a_root_and_the_leaf_must_be_new() {
        let roots = CreationRoots(vec![root().with_file_name("other"), root()]);
        let request = claim(&root().join("alias/new.veltopack"));
        let outside = roots.create_with(
            request.clone(),
            |_| panic!(),
            |_| Ok(root().with_file_name("approved-elsewhere")),
            |_| panic!(),
        );
        assert_eq!(outside["code"], "forbidden");
        let existing = roots.create_with(request.clone(), |_| panic!(), |_| Ok(root()), |_| false);
        assert_eq!(existing["code"], "already_exists");
        for reused in [true, false] {
            let path = root().join("real").join("new.veltopack");
            let reply = roots.create_with(request.clone(), |sent| {
                assert_eq!(sent, claim(&path));
                json!({"ok":true,"result":{"project":path,"session_id":"s","build":velto_protocol::build_info(),
                    "reused":reused,"credential":"a".repeat(64)}})
            }, |_| Ok(root().join("real")), |file| file == path);
            assert_eq!(reply["ok"], !reused);
            assert_eq!(reply["result"].get("credential").is_some(), !reused);
        }
    }
}
