//! File commands share the engine's session and never overwrite another project.
use super::*;
use std::path::Path;

pub(super) const EMPTY: &str = "velto 1\ntitle \"Untitled\"\ntempo 120\nmeter 4/4\nbars 16\n\ntrack keys \"Keys\"\n  sound triangle\n  gain -9\n  clip first 1:1 start\nend\n\npattern start 1\nend\nfinish\n";

pub(super) fn write_new(
    path: &Path,
    source: &str,
    origin: Option<(&Path, &str)>,
    verify: impl Fn() -> Outcome<()>,
) -> Outcome<()> {
    crate::package_workspace::check_destination(path).map_err(invalid)?;
    format::parse_with_states(source).map_err(invalid)?;
    let parent = path
        .parent()
        .ok_or_else(|| invalid("Missing project directory"))?;
    let mut tmp = NamedTempFile::new_in(parent).map_err(io_error)?;
    tmp.write_all(source.as_bytes()).map_err(io_error)?;
    tmp.as_file().sync_all().map_err(io_error)?;
    if let Some((origin, original)) = origin {
        verify()?;
        if path.try_exists().map_err(io_error)? {
            return Err(invalid("The destination already exists."));
        }
        crate::resource_pool::copy_resources(original, origin, path, source).map_err(io_error)?;
    }
    verify()?;
    tmp.persist_noclobber(path)
        .map(drop)
        .map_err(|e| io_error(e.error))
}

pub(super) fn project_extension(path: &Path) -> Outcome<()> {
    if !path
        .extension()
        .is_some_and(|v| v.eq_ignore_ascii_case("velto"))
    {
        return Err(invalid("Expected a .velto file"));
    }
    Ok(())
}

pub(super) fn package_extension(path: &Path) -> Outcome<()> {
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("veltopack"))
    {
        Ok(())
    } else {
        Err(invalid("Expected a .veltopack project."))
    }
}

/// Publish the validated source and its resources in one no-clobber operation.
/// Keep the actual file open until the caller has verified ownership.
pub(super) fn write_package(
    path: &Path,
    source: &str,
    origin: Option<(&Path, &str)>,
    verify: impl Fn() -> Outcome<()>,
) -> Outcome<std::fs::File> {
    package_extension(path)?;
    templates::check_destination(path)?;
    crate::package_workspace::check_destination(path).map_err(invalid)?;
    let parent = path
        .parent()
        .ok_or_else(|| invalid("Missing package directory."))?;
    if path.try_exists().map_err(io_error)? {
        return Err(invalid("The destination already exists."));
    }
    let stage = tempfile::tempdir_in(parent).map_err(io_error)?;
    write_new(&stage.path().join("project.velto"), source, origin, &verify)?;
    let mut package = NamedTempFile::new_in(parent).map_err(io_error)?;
    crate::package::write(stage.path(), package.as_file_mut(), "copy").map_err(|e| ("io", e))?;
    package.as_file().sync_all().map_err(io_error)?;
    verify()?;
    package
        .persist_noclobber(path)
        .map_err(|e| io_error(e.error))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_package_requires_an_unused_public_name_and_rechecks_its_source() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("draft.veltopack");
        assert!(write_package(&dest.with_extension("velto"), EMPTY, None, || Ok(())).is_err());
        let count = std::cell::Cell::new(0);
        assert!(
            write_package(&dest, EMPTY, None, || {
                count.set(count.get() + 1);
                if count.get() > 1 {
                    return Err(conflict());
                }
                Ok(())
            })
            .is_err()
        );
        assert!(!dest.exists());
        let source = identity::independent(EMPTY);
        drop(write_package(&dest, &source, None, || Ok(())).unwrap());
        assert!(write_package(&dest, EMPTY, None, || Ok(())).is_err());
        let scratch = tempfile::tempdir().unwrap();
        crate::package::unpack(&dest, scratch.path()).unwrap();
        assert_eq!(
            std::fs::read_to_string(scratch.path().join("project.velto")).unwrap(),
            source
        );
    }
}
