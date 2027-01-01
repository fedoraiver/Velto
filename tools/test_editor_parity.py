"""Evidence for disposable editor transfers. Never start a session."""
from copy import deepcopy
from pathlib import Path
import tempfile
import unittest

import editor_parity_tests as editor


class TransferTests(unittest.TestCase):
    def setUp(self):
        root = tempfile.TemporaryDirectory()
        self.addCleanup(root.cleanup)
        self.package = Path(root.name) / "Fixture.veltopack"
        self.local = dict(lane="macos-arm64", host=editor.HOSTS["macos-arm64"][2], batch="test-1",
                          commit="a" * 40, tree="b" * 40,
                          build=dict(id="aaaaaaaa-20270101010101000000000", commit="aaaaaaaa",
                                     built_at="2027-01-01T01:01:01Z"),
                          binaries={"velto-engine": "c" * 64, "velto-cli": "d" * 64})
        self.other = dict(self.local, lane="windows-x64", host=editor.HOSTS["windows-x64"][2])

    def test_archive_is_bound_to_its_bytes_and_both_lanes(self):
        editor.emit(self.package, b"source\r\n", self.other)
        self.assertEqual(editor.verified_peer(self.package, self.local), b"source\r\n")
        with self.assertRaises(ValueError):
            editor.verified_peer(self.package, self.other)
        with self.assertRaises(FileExistsError):
            editor.emit(self.package, b"new", self.local)
        self.package.write_bytes(b"changed")
        with self.assertRaises(ValueError):
            editor.verified_peer(self.package, self.local)

    def test_incomplete_or_mismatched_reports_cannot_pass(self):
        for key in ("batch", "commit", "tree", "host", "lane", "build", "binaries"):
            path = self.package.with_name(key + ".veltopack")
            bad = deepcopy(self.other)
            bad[key] = "different"
            editor.emit(path, b"fixture", bad)
            with self.subTest(field=key), self.assertRaises(ValueError):
                editor.verified_peer(path, self.local)
