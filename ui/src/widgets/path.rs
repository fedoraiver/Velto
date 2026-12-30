use std::borrow::Cow;

/// Format a filesystem path for UI text. Keep the original path for I/O and requests.
pub(crate) fn display_path(path: &str) -> Cow<'_, str> {
    #[cfg(windows)]
    if let Some(verbatim) = path.strip_prefix(r"\\?\") {
        use std::path::{Component, Path, Prefix};

        if let Some(Component::Prefix(prefix)) = Path::new(path).components().next() {
            match prefix.kind() {
                Prefix::VerbatimDisk(_) if verbatim.as_bytes().get(2) == Some(&b'\\') => {
                    return Cow::Borrowed(verbatim);
                }
                Prefix::VerbatimUNC(server, share) if !server.is_empty() && !share.is_empty() => {
                    return Cow::Owned(format!(r"\\{}", &verbatim[4..]));
                }
                _ => {}
            }
        }
    }
    Cow::Borrowed(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn windows_paths_keep_the_drive_or_network_share_in_display_text() {
        let path = "C:\\Projects\\\u{65c5}\u{7a0b}.veltopack";
        assert_eq!(display_path(&format!(r"\\?\{path}")), path);
        assert_eq!(
            display_path(r"\\?\UNC\studio\projects\Sketch.veltopack"),
            r"\\studio\projects\Sketch.veltopack"
        );
    }

    #[test]
    fn ordinary_paths_and_special_namespaces_keep_their_spelling() {
        for path in [
            "",
            "/home/projects/Sketch.veltopack",
            "Media/voice.wav",
            r"C:\Projects\Sketch.veltopack",
            r"\\studio\projects\Sketch.veltopack",
            r"\\?\Volume{example}\Sketch.veltopack",
            r"\\.\COM1",
            r"\\?\C:relative.veltopack",
            r"\\?\UNC\studio",
        ] {
            assert_eq!(display_path(path), path);
        }
    }
}
