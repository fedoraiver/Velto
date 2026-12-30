use egui::{Response, TextEdit, Ui, WidgetText};
use std::{borrow::Cow, fmt};

/// A borrowed filesystem path for GUI text. Never use its presentation for I/O or identity.
#[derive(Clone, Copy)]
pub(crate) struct UiPath<'a>(&'a str);

impl<'a> UiPath<'a> {
    pub(crate) fn new(path: &'a str) -> Self {
        Self(path)
    }

    pub(crate) fn raw(self) -> &'a str {
        self.0
    }

    fn text(self) -> Cow<'a, str> {
        let path = self.raw();
        #[cfg(windows)]
        if let Some(verbatim) = path.strip_prefix(r"\\?\") {
            use std::path::{Component, Path, Prefix};

            if let Some(Component::Prefix(prefix)) = Path::new(path).components().next() {
                match prefix.kind() {
                    Prefix::VerbatimDisk(_) if verbatim.as_bytes().get(2) == Some(&b'\\') => {
                        return Cow::Borrowed(verbatim);
                    }
                    Prefix::VerbatimUNC(server, share)
                        if !server.is_empty() && !share.is_empty() =>
                    {
                        return Cow::Owned(format!(r"\\{}", &verbatim[4..]));
                    }
                    _ => {}
                }
            }
        }
        Cow::Borrowed(path)
    }
}

impl fmt::Display for UiPath<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(&self.text())
    }
}

impl fmt::Debug for UiPath<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.text(), f)
    }
}

pub(crate) fn display_path(path: &str) -> Cow<'_, str> {
    UiPath::new(path).text()
}

/// Keep egui's selection, IME and undo offsets relative to the visible spelling.
pub(crate) fn path_field(
    ui: &mut Ui,
    raw: &mut String,
    hint: impl Into<WidgetText>,
    width: f32,
) -> Response {
    let mut visible = display_path(raw).into_owned();
    let response = super::text_field(
        ui,
        TextEdit::singleline(&mut visible)
            .hint_text(hint)
            .desired_width(width),
    );
    if response.changed() && visible.as_str() != display_path(raw).as_ref() {
        *raw = visible;
    }
    response
}

/// An edit to one folder must not rewrite the other grants in the same field.
pub(crate) fn path_list_field(ui: &mut Ui, raw: &mut String) -> Response {
    let rows: Vec<_> = raw.split('\n').map(display_path).collect();
    let mut visible = rows.join("\n");
    let response = super::text_field(
        ui,
        TextEdit::multiline(&mut visible)
            .desired_rows(2)
            .desired_width(f32::INFINITY),
    );
    if response.changed() {
        let mut edited: Vec<_> = visible.split('\n').collect();
        let leading = rows
            .iter()
            .zip(&edited)
            .take_while(|(a, b)| a.as_ref() == **b)
            .count();
        let trailing = rows[leading..]
            .iter()
            .rev()
            .zip(edited[leading..].iter().rev())
            .take_while(|(a, b)| a.as_ref() == **b)
            .count();
        for (line, original) in edited.iter_mut().take(leading).zip(raw.split('\n')) {
            *line = original;
        }
        for (line, original) in edited.iter_mut().rev().take(trailing).zip(raw.rsplit('\n')) {
            *line = original;
        }
        *raw = edited.join("\n");
    }
    response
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
            r"\\?\GLOBALROOT\Device\HarddiskVolume1\song",
            r"\\?\PIPE\Studio",
            r"\\?\UNC\\share\song",
            r"\\?\1:\song",
            r"Message: \\?\C:\literal",
        ] {
            assert_eq!(display_path(path), path);
            assert_eq!(UiPath::new(path).to_string(), path);
        }
    }

    #[test]
    fn ui_path_display_keeps_literals_and_raw_values_distinct() {
        let friendly = format!(
            "d:\\{}\u{8def}\u{5f84}\\\u{1f3b5}.wav",
            "Material\\".repeat(40)
        );
        let extended = format!(r"\\?\{friendly}");
        let path = UiPath::new(&extended);
        let expected = if cfg!(windows) { &friendly } else { &extended };
        let label = r"Take \\?\C:\literal";
        assert_eq!(format!("{label}\n{path}"), format!("{label}\n{expected}"));
        assert_eq!(format!("{path:?}"), format!("{expected:?}"));
        assert_eq!(path.raw(), extended);
        assert_eq!(path.to_string(), display_path(path.raw()).as_ref());
    }

    #[test]
    fn ui_path_field_preserves_raw_until_an_actual_edit() {
        let ctx = egui::Context::default();
        let raw = r"\\?\UNC\studio\share\mix.wav";
        let mut value = raw.to_owned();
        let shown = if cfg!(windows) {
            r"\\studio\share\mix.wav"
        } else {
            raw
        };
        let frame = |value: &mut String, events| {
            let mut changed = false;
            let mut out = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    let response = path_field(ui, value, "", 400.);
                    response.request_focus();
                    changed |= response.changed();
                },
            );
            out.textures_delta.clear();
            (out, changed)
        };
        for _ in 0..2 {
            let (out, changed) = frame(&mut value, vec![]);
            assert!(!changed);
            assert!(
                out.shapes
                    .iter()
                    .any(|s| matches!(&s.shape, egui::Shape::Text(t)
                if t.galley.text() == shown))
            );
            assert_eq!(value, raw);
        }
        assert!(frame(&mut value, vec![egui::Event::Text("x".into())]).1);
        assert_eq!(value, format!("{shown}x"));
    }
}
