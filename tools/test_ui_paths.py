"""Examples of path display mistakes and raw values that must remain untouched."""

import unittest

from check_ui_paths import violations


class TestUiPaths(unittest.TestCase):
    def check(self, source, expected):
        lines = violations(f"fn draw() {{\n{source}\n}}")
        self.assertEqual(bool(lines), expected, source)

    def test_unformatted_path_in_widget_or_message(self):
        for source in [
            "response.on_hover_text(&module.path);",
            'response.on_disabled_hover_text(format!("{label}\\n{}", module.path));',
            'ui.label(format!("{} {}", display_path(&a.path), b.path));',
            'ui.colored_label(color, format!("{file_path:?}"));',
            'ui.label(format!("done {path}", path = status.path));',
            'format!("{}\\n{}", class.cid,\n module.path);',
            'let text = entry.file.to_string_lossy(); ui.monospace(text);',
            "let alias = &module.path; ui.button(alias);",
            'let mut alias = ""; alias = &module.path; ui.small(alias);',
            'ui.label(if ready { &module.path } else { "None" });',
            'ui.label(result.get("path").unwrap().as_str().unwrap());',
            'ui.label(format!("Info {}", format_args!("{}", module.path)));',
            'self.notice = reply["result"]["path"].as_str().unwrap_or_default().into();',
            'self.note = path.to_string();',
            'hint.push_str(&module.path);',
            'Label::new(row.project.clone());',
            'Button::new(entry.file.display().to_string());',
            'TextEdit::singleline(&mut self.output_path);',
            'TextEdit::multiline(&mut open.directories);',
            'ui.text_edit_singleline(&mut self.directory);',
            'messages.post(ui_path.raw(), true, None);',
            'let shown = UiPath::new(&m.path); ui.label(shown.raw());',
        ]:
            with self.subTest(source=source):
                self.check(source, True)

    def test_display_boundaries_and_non_display_uses(self):
        for source in [
            'ui.label(widgets::display_path(&module.path));',
            'ui.label(format!("{} {}", class.name, UiPath::new(&module.path)));',
            'ui.label(if ready { display_path(&module.path) } else { "None".into() });',
            'let path = UiPath::new(raw); format!("{path}");',
            'let path = display_path(&m.path); Label::new(path.clone());',
            'ui.selectable_label(self.path == path, display_path(path));',
            'ui.label(format!("{{path}} {}", path.index));',
            'ui.label("module.path"); // ui.label(path)',
            'ui.label(number.display(ctx, doc, value));',
            'json!({"path": ui_path.raw()});',
            'let id = ui.id().with((&module.path, &doc.file));',
            'let path = folder.to_string_lossy().into_owned(); self.path = path;',
            'open.directories.push_str(dir);',
            'let title = path.file_name().unwrap().to_string_lossy(); ui.label(title);',
            'widgets::path_field(ui, &mut self.path, "", width);',
            'ui.label(file["bytes"].to_string());',
        ]:
            with self.subTest(source=source):
                self.check(source, False)

    def test_reports_real_source_line_even_after_test_module(self):
        source = """#[cfg(test)]
mod tests { fn fixture() { ui.label(path); } }
fn draw() {
    ui.label(
        &module.path
    );
}
"""
        self.assertEqual(violations(source), [4])
