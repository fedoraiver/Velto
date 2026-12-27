"""Exercise the documentation checker against isolated repositories."""

from contextlib import redirect_stderr, redirect_stdout
from io import StringIO
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

import doc_sync


class SourceLanguageTests(unittest.TestCase):
    def test_chinese_text_belongs_in_resources(self):
        root = Path(__file__).resolve().parents[1]
        for folder in ("cli", "protocol", "engine", "ui", "tools"):
            for path in (root / folder).rglob("*"):
                if path.suffix in {".rs", ".py", ".ps1"}:
                    self.assertNotRegex(path.read_text("utf-8"), r"[\u3400-\u9fff]", str(path))


class DocSyncTests(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.en = self.root / "guide.md"
        self.zh = self.root / "guide.zh.md"
        self.meta = self.root / "guide.i18n.yaml"
        self.pair()

    def pair(self, en="", zh=""):
        self.en.write_text("# Guide\n\nEnglish | [" + doc_sync.LANGUAGE_LABEL + "](guide.zh.md)\n\n## Use\n\n" + en,
                           encoding="utf-8")
        self.zh.write_text("# Manual\n\n[English](guide.md) | " + doc_sync.LANGUAGE_LABEL + "\n\n## Usage\n\n" + zh,
                           encoding="utf-8")

    def check(self, *args, status=0):
        output = StringIO()
        with redirect_stdout(output):
            result = doc_sync.main(list(map(str, args)), self.root)
        self.assertEqual(result, status, output.getvalue())
        return output.getvalue()

    def test_confirmation_is_explicit_and_scoped(self):
        (self.root / "other.md").touch()
        with redirect_stderr(StringIO()), self.assertRaises(SystemExit):
            self.check("--write")
        self.check("--write", "--all", status=1)
        self.assertFalse(self.meta.exists())
        self.check("--write", self.zh)
        self.check(self.en, self.meta, self.root / "guide")
        self.assertIn("other.zh.md", self.check(status=1))

    def test_changes_report_section_and_language(self):
        self.pair("One\n\n## Use\n\nTwo", "A\n\n## Usage\n\nB")
        self.check("--write", "--all")
        before = self.meta.read_bytes()
        self.pair("New\n\n## Use\n\nTwo", "A\n\n## Usage\n\nSecond")
        output = self.check(status=1)
        self.assertIn("/guide/use (en)", output)
        self.assertIn("/guide/use~2 (zh)", output)
        self.assertEqual(output, self.check("--list"))
        self.assertEqual(before, self.meta.read_bytes())
        self.check("--write", self.en)
        self.check()

    def test_code_must_match_but_is_not_hashed(self):
        code = "```python\n# A comment\nprint(1)\n```\n"
        self.pair(code, code)
        self.check("--write", "--all")
        updated = code.replace("1", "2")
        self.pair(updated, code)
        self.assertIn("structure mismatch", self.check("--write", self.en, status=1))
        self.pair(updated, updated)
        self.zh.write_bytes(self.zh.read_text(encoding="utf-8").replace("\n", "\r\n").encode())
        self.check()

    def test_structural_mismatches_block_confirmation(self):
        for en, zh in [
            ("## One", "### A"),
            ("- A\n- B", "- X"),
            ("1. First", "2. First"),
            ("1. First", "- First"),
            ("| A | B |\n|---|---|", "| X |\n|---|"),
            ("| A |\n|---|\n| 1 |", "| X |\n|---|"),
            ("[A](https://example.org?a#b)", "[X](https://example.org?a#c)"),
            ("```rust\n```", "```text\n```"),
        ]:
            with self.subTest(en=en, zh=zh):
                self.pair(en, zh)
                self.assertIn("structure mismatch", self.check("--write", "--all", status=1))
                self.assertFalse(self.meta.exists())

    def test_switchers_and_local_links(self):
        self.pair("[Use](guide.md#use)", "[Usage](guide.zh.md#use)")
        self.check("--write", "--all")
        self.pair("[Use](guide.md#use)", "[Usage](guide.md#use)")
        self.assertIn("wrong language", self.check("--write", "--all", status=1))
        self.pair("[Use](missing.md)", "[Usage](missing.zh.md)")
        self.assertIn("broken local link", self.check(status=1))
        self.pair()
        self.zh.write_text("# Manual\n\n[English](other.md) | " + doc_sync.LANGUAGE_LABEL + "\n", encoding="utf-8")
        self.assertIn("expected an H1", self.check(status=1))

    def test_missing_or_invalid_record_and_orphans(self):
        self.assertIn("guide.i18n.yaml", self.check(status=1))
        self.meta.write_text("tampered", encoding="utf-8")
        self.assertIn("invalid record", self.check(status=1))
        self.en.unlink()
        self.zh.unlink()
        self.assertIn("guide.md, guide.zh.md", self.check(status=1))

    def test_skill_frontmatter_and_isolated_review_fixtures(self):
        fixtures = self.root / "tmp/review-docs/test-fixtures"
        fixtures.mkdir(parents=True)
        (fixtures / "unpaired.md").touch()
        skill = self.root / ".agents/skills/review-docs"
        skill.mkdir(parents=True)
        en = skill / "SKILL.md"
        zh = skill / "SKILL.zh.md"
        header = "---\nname: review-docs\ndescription: Review\n---\n"
        body = "\n\n```text\n# Shared\n```\n"
        en.write_text(header + "# Review\n\nEnglish | [" + doc_sync.LANGUAGE_LABEL + "](SKILL.zh.md)" + body, encoding="utf-8")
        zh.write_text("# Review\n\n[English](SKILL.md) | " + doc_sync.LANGUAGE_LABEL + body, encoding="utf-8")
        self.check("--write", "--all")
        self.check()
        en.write_text(en.read_text(encoding="utf-8").replace("description: Review", "description: Edit"),
                      encoding="utf-8")
        self.assertIn("/review (en)", self.check(status=1))
        en.write_text("---\nname: broken\n", encoding="utf-8")
        self.assertIn("unterminated skill frontmatter", self.check(status=1))
