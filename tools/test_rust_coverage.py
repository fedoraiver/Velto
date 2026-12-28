from contextlib import redirect_stdout
from io import StringIO
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import rust_coverage as coverage


class ScopeTests(unittest.TestCase):
    def test_reviewed_scope_excludes_mixed_and_audio_tests(self):
        excluded = {
            "engine": [
                "session::tests::play_restarts_at_rounded_end",
                "session::files::tests::reopening_current_project_preserves_history_but_reloads_external_changes",
                "session::edit_tests::connections_resolve_forward_ids_and_reject_cycles",
                "session::edit_tests::transaction_preview_commit_conflicts_and_single_undo",
                "scripts::tests::snapshot_is_immutable_and_failed_blocks_do_not_enqueue_anything",
            ],
            "ui": [
                "editor::live_tests::live_gui_parity",
                "arrangement::tests::ruler_drag_sets_region_and_click_seeks_relative_to_clip",
            ],
        }
        for package, spec in coverage.SCOPE.items():
            self.assertTrue(set(spec["tests"]).isdisjoint(excluded.get(package, [])))
            for test in spec["tests"]:
                self.assertNotRegex(test, r"(^|::)(audio|transport|live_tests|graph_tests)::")
            for name in spec["sources"]:
                self.assertNotRegex(name, r"(^|/)(audio|wav|transport|graph|live_tests|tests)(/|\.)")
                self.assertTrue((coverage.ROOT / package / "src" / name).is_file())

    def test_new_names_are_skipped_even_if_they_contain_an_allowed_name(self):
        tests = coverage.SCOPE["cli"]["tests"]
        extra = [tests[0] + "_with_device", "other::" + tests[0], "new_test"]
        listing = "\n".join(f"{name}: test" for name in tests + extra)
        plan = coverage.select("cli", listing)
        self.assertEqual(plan["skipped"], sorted(extra))
        with self.assertRaises(RuntimeError):
            coverage.select("cli", f"{tests[0]}: test")
        with patch.dict(coverage.SCOPE, cli={"tests": []}), self.assertRaises(RuntimeError):
            coverage.select("cli", listing)

    def test_excluded_modules_cannot_be_enabled_by_the_list(self):
        for name in ["audio::tests::example", "session::transport::tests::example",
                     "editor::live_tests::future"]:
            with patch.dict(coverage.SCOPE, engine={"tests": [name]}):
                with self.assertRaisesRegex(RuntimeError, "Excluded test module"):
                    coverage.select("engine", f"{name}: test")

    def test_empty_media_checks_never_allow_sample_access_or_unrelated_returns(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "audio" / "media.rs"
            path.parent.mkdir()
            path.write_text(
                "let mut pitch = HashMap::<_, Vec<_>>::new();\n"
                "self.preview = None;\nif self.current.0.is_empty() {\n"
                "    return;\n}\ndecode();\nreturn;\nself.preview = None; render();\n",
                encoding="utf-8",
            )
            coverage.check_audio(path, {1: 1, 2: 1, 3: 1, 4: 1, 5: 1, 6: 0})
            for number in (6, 7, 8):
                with self.assertRaisesRegex(RuntimeError, f"media.rs:{number}"):
                    coverage.check_audio(path, {number: 1})
            other = path.parent / "other" / "media.rs"
            other.parent.mkdir()
            other.write_bytes(path.read_bytes())
            with self.assertRaisesRegex(RuntimeError, "Unexpected audio execution"):
                coverage.check_audio(other, {2: 1})

    def test_stream_guard_is_allowed_but_rendering_fails_the_audit(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "transport.rs"
            path.write_text("pub(super) fn update_audio(&mut self) {\n    render();\n}\n",
                            encoding="utf-8")
            coverage.check_audio(path, {1: 2, 2: 0, 3: 2})
            with self.assertRaisesRegex(RuntimeError, "Unexpected audio execution"):
                coverage.check_audio(path, {1: 2, 2: 1, 3: 2})

    def test_only_the_empty_pending_input_check_can_run(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "audio" / "live" / "input.rs"
            path.parent.mkdir(parents=True)
            path.write_text("if !self.held.is_empty() {\n    self.release();\n}\n", encoding="utf-8")
            coverage.check_audio(path, {1: 2, 2: 0, 3: 2})
            with self.assertRaisesRegex(RuntimeError, "Unexpected audio execution"):
                coverage.check_audio(path, {1: 2, 2: 1, 3: 2})

    def test_exact_execution_and_isolated_profiles(self):
        names = coverage.SCOPE["cli"]["tests"]
        plan = {"cli": {"selected": names, "skipped": []}}
        with tempfile.TemporaryDirectory() as directory:
            work = Path(directory)
            for file in ["discovery-1.profraw", "cli-2.profraw"]:
                (work / file).touch()
            results = "".join(f"test {test} ... ok\n" for test in names)
            with patch.object(coverage, "run", return_value=results) as run, redirect_stdout(StringIO()):
                raw = coverage.execute({"cli": "binary"}, plan, work, {})
                self.assertEqual([work / "cli-2.profraw"], raw)
                self.assertIn("--exact", run.call_args.args)
                self.assertEqual(run.call_args.args[-len(names):], tuple(names))
                run.return_value = results.replace("ok", "ignored")
                with self.assertRaises(RuntimeError):
                    coverage.execute({"cli": "binary"}, plan, work, {})


class ReportTests(unittest.TestCase):
    def test_inline_test_module_and_methods_are_removed(self):
        source = """impl Example {
    #[cfg(test)]
    fn helper() {
    }
    fn production() {}
}
#[cfg(test)]
mod tests {
    fn test() {}
}
"""
        self.assertEqual(coverage.test_lines(source), {2, 3, 4, 7, 8, 9, 10})
        with self.assertRaises(RuntimeError):
            coverage.test_lines("#[cfg(test)]\nfn test() {}")

    def test_multiline_method_stops_before_the_next_production_item(self):
        signature = """    #[cfg(test)]
    fn dispatch(
        &mut self,
        key: &str,
    ) -> Option<String> {
        None
    }
    fn keep(&self) {}
"""
        self.assertEqual(coverage.test_lines(signature), set(range(1, 8)))
        with self.assertRaisesRegex(RuntimeError, "signature"):
            coverage.test_lines(signature.replace("    ) -> Option<String> {", "    fn keep() {"))

    def test_unexpected_or_missing_sources_fail(self):
        expected = {Path("src/main.rs")}
        for output in ["", "SF:src/audio.rs\nDA:1,3", "SF:src/main.rs\nSF:src/main.rs"]:
            with self.assertRaises(RuntimeError):
                coverage.parse_lcov(output, expected)

    def test_reports_use_a_single_weighted_denominator(self):
        files = {"cli/src/main.rs": {1: 2, 3: 0, 5: 0}, "ui/src/editor.rs": {12: 1}}
        fields = {"release": "test", "LLVM version": "test", "host": "test"}
        with tempfile.TemporaryDirectory() as directory, patch.object(coverage, "SCOPE", ["cli", "ui"]):
            path = Path(directory)
            with redirect_stdout(StringIO()):
                coverage.report(files, {}, fields, path)
            summary = json.loads((path / "report.json").read_text(encoding="utf-8"))
            self.assertEqual(summary["total"], {"covered": 2, "lines": 4, "percent": 50})
            self.assertEqual(summary["packages"]["cli"]["percent"], 33.33)
            self.assertIn("50.00%", (path / "report.txt").read_text(encoding="utf-8"))
            lcov = (path / "lcov.info").read_text(encoding="utf-8")
            restored = coverage.parse_lcov(lcov, set(map(Path, files)))
            self.assertEqual({p.as_posix(): data for p, data in restored.items()}, files)
