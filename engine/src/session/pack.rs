//! Package a reviewed portable collection without switching the session or
//! granting access to the destination. Only confirmation creates temp files.
use super::*;
use crate::package;
use sha2::{Digest, Sha256};
use std::path::Path;

#[cfg(test)]
#[path = "pack/tests.rs"]
mod tests;

fn local_name(path: &Path) -> Outcome<&str> {
    let name = path
        .to_str()
        .ok_or_else(|| invalid("Expected a UTF-8 package path."))?;
    #[cfg(windows)]
    let name = name.strip_prefix(r"\\?\").unwrap_or(name);
    Ok(name)
}

fn stale() -> (&'static str, String) {
    (
        "conflict",
        "Package inputs changed. Preview the package again.".into(),
    )
}

impl Session {
    fn verify_pack_resources(&self) -> Outcome<()> {
        if let Some(workspace) = &self.workspace {
            workspace
                .verify_resource_owners()
                .map_err(|reason| ("conflict", reason))?;
        }
        Ok(())
    }

    pub(super) fn pack_project(
        &self,
        revision: u64,
        path: &str,
        preview_id: Option<&str>,
        media_mode: &str,
    ) -> Outcome<Value> {
        self.check(revision)?;
        if !Path::new(path)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("veltopack"))
            || !matches!(media_mode, "copy" | "symlink")
        {
            return Err(invalid(
                "Choose a new .veltopack file and copy or symlink media mode.",
            ));
        }
        let target = collect::destination(self.output_base(), path)?;
        let name = local_name(&target)?;
        // An external move can leave the original path vacant. A copy must
        // never recreate it, even when the draft is the only surviving copy.
        #[cfg(windows)]
        let original = Path::new(&local_name(self.output_base())?.to_lowercase())
            == Path::new(&name.to_lowercase());
        #[cfg(not(windows))]
        let original = self.output_base() == target;
        if original {
            return Err(invalid("Choose a different path for the new package."));
        }
        self.verify_pack_resources()?;
        self.with_package_access(&target, path, preview_id, media_mode, |preview_id| {
            // The collector previews a nonexistent destination without creating it.
            // Its internal token binds the inputs, independent of temporary names
            // and the new project ID. Bind the reviewed public token to the output.
            let mut result = self.collect_for_pack(revision, name, None, media_mode)?;
            let inner = result["preview_id"]
                .as_str()
                .ok_or_else(|| invalid("Missing collection preview."))?;
            let mut digest = Sha256::new();
            serde_json::to_writer(&mut digest, &("pack_project", name, media_mode, inner))
                .map_err(|e| invalid(e.to_string()))?;
            let token = format!("{:x}", digest.finalize());
            if let Some(reviewed) = preview_id {
                if reviewed != token {
                    return Err(stale());
                }
                let parent = target.parent().unwrap();
                let mut output = NamedTempFile::new_in(parent).map_err(io_error)?;
                let stage = tempfile::tempdir().map_err(io_error)?;
                let root = stage.path().join("collection");
                let manifest = self.resource_pool()?.manifest_stamp();
                result =
                    self.collect_for_pack(revision, local_name(&root)?, Some(inner), media_mode)?;
                let index = package::write_indexed(&root, output.as_file_mut(), media_mode)
                    .map_err(|e| ("io", e))?;
                let mut embedded = 0;
                for item in result["files"].as_array().ok_or_else(stale)? {
                    let path = item["path"].as_str().ok_or_else(stale)?;
                    if media_mode == "symlink" && !package::freeze_path(path) {
                        continue;
                    }
                    embedded += 1;
                    let hash = sha2::digest::Output::<Sha256>::from(
                        *index.get(Path::new(path)).ok_or_else(stale)?,
                    );
                    if item["fingerprint"] != format!("{hash:x}") {
                        return Err(stale());
                    }
                }
                if index
                    .keys()
                    .filter(|path| path.starts_with("Media"))
                    .count()
                    != embedded
                {
                    return Err(stale());
                }
                output.as_file().sync_all().map_err(io_error)?;
                self.verify_pack_resources()?;
                self.verify_source()?;
                if self.resource_pool()?.manifest_stamp() != manifest
                    || collect::destination(self.output_base(), path)? != target
                {
                    return Err(conflict());
                }
                output
                    .persist_noclobber(&target)
                    .map_err(|e| io_error(e.error))?;
            }
            result["preview_id"] = json!(token);
            result["path"] = json!(path);
            result["project"] = json!(name);
            Ok(result)
        })
    }
}
