"""Synthetic Cargo and Mach-O fixtures. No compiler, desktop or Manager is run."""

from copy import deepcopy
import json
import os
from pathlib import Path
import plistlib
import struct
import tempfile
import unittest
from unittest.mock import patch

import package_macos as mac


BUILD = mac.Build("0.1.0", "abc12345-20270101010203000000000", "2027-01-01T01:02:03Z")
PURPOSE = "Velto uses the microphone to monitor and record inputs you arm."
ENGINE = {"CFBundleIdentifier": "org.velto.engine", mac.MICROPHONE: PURPOSE}


def executable(name, *, build=BUILD, embedded=ENGINE, cpu=0x100000C, target=1, finder=True):
    """Model only the inspected sections. The text payload has no program code."""
    sections = {
        b"__text": name.encode(),
        b"__const": build.identity.encode() + b"\0" + build.built_at.encode(),
    }
    if name == "velto-engine" and embedded is not None:
        sections[b"__info_plist"] = plistlib.dumps(embedded)
    if name == "velto-gui" and finder:
        sections[b"__cstring"] = b"org.velto.desktop\0"
        sections[b"__objc_classname"] = b"VeltoFinder\0"
        sections[b"__objc_methname"] = b"willLaunch:\0open:reply:\0reopen:reply:\0"
    size = 72 + len(sections) * 80
    header = struct.pack("<8I", 0xFEEDFACF, cpu, 0, 2, 2, size + 24, 0, 0)
    version = struct.pack("<6I", 0x32, 24, target, 0x0C0100, 0, 0)
    segment = struct.pack("<II16s40xII", 0x19, size, b"__TEXT", len(sections), 0)
    offset = len(header) + len(version) + size
    for key, value in sections.items():
        segment += struct.pack("<16s16sQQI28x", key, b"__TEXT", 0, len(value), offset)
        offset += len(value)
    return header + version + segment + b"".join(sections.values())


class MacPackage(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.app = self.root / "Local Build.app"
        self.programs = {name: self.root / name for name in mac.PROGRAMS}
        for name, path in self.programs.items():
            path.write_bytes(executable(name))
            path.chmod(0o755)
        self.icon = self.root / "velto.png"
        self.icon.write_bytes(b"\x89PNG\r\n\x1a\n" + struct.pack(">I4sII", 13, b"IHDR", 256, 256))

    def package(self):
        with patch("subprocess.run", side_effect=AssertionError("unexpected process")):
            mac.package(self.app, BUILD, self.programs, self.icon)
            self.assertEqual(mac.verify(self.app), BUILD)

    def test_static_bundle_has_four_siblings_only_and_localized_consent(self):
        (self.root / "velto_vst3.dll").write_bytes(b"unrelated")
        self.package()
        contents = self.app / "Contents"
        self.assertEqual({f.name for f in (contents / "MacOS").iterdir()}, set(mac.PROGRAMS))
        info = plistlib.loads((contents / "Info.plist").read_bytes())
        self.assertEqual(info["CFBundleExecutable"], "velto-gui")
        self.assertEqual(info["LSMinimumSystemVersion"], "12.1.0")
        self.assertEqual(info[mac.MICROPHONE], PURPOSE)
        self.assertEqual(mac.localized("en")[mac.MICROPHONE], PURPOSE)
        self.assertNotEqual(mac.localized("zh-Hans")[mac.MICROPHONE], PURPOSE)
        doc, = info["CFBundleDocumentTypes"]
        uti, = info["UTExportedTypeDeclarations"]
        self.assertEqual(doc["LSHandlerRank"], "Alternate")
        self.assertEqual(doc["LSItemContentTypes"], [uti["UTTypeIdentifier"]])
        self.assertEqual(uti["UTTypeConformsTo"], ["public.data"])
        self.assertEqual(uti["UTTypeTagSpecification"], {"public.filename-extension": ["veltopack"]})

    def test_relative_output_and_static_verification_use_the_callers_directory(self):
        previous = Path.cwd()
        self.addCleanup(os.chdir, previous)
        os.chdir(self.root)
        with (patch.object(mac.platform, "system", return_value="Darwin"),
              patch.object(mac.platform, "machine", return_value="arm64"),
              patch.object(mac, "compile_programs", return_value=(BUILD, self.programs, self.icon)) as build,
              patch("subprocess.run", side_effect=AssertionError("unexpected process")),
              patch("builtins.print") as log):
            for option in ["--output", "--verify"]:
                with patch("sys.argv", ["package_macos.py", option, self.app.name]):
                    mac.main()
                self.assertIn(BUILD.identity, log.call_args.args[0])
            build.assert_called_once_with(False)
            self.assertTrue(self.app.is_dir())

    def test_incomplete_mixed_or_incompatible_inputs_leave_no_output(self):
        bad = mac.Build(BUILD.version, BUILD.identity[:-1] + "1", BUILD.built_at)
        for name, options in [
            ("velto-engine", {"embedded": None}),
            ("velto-engine", {"embedded": {**ENGINE, mac.MICROPHONE: "other"}}),
            ("velto-engine", {"embedded": {**ENGINE, "CFBundleIdentifier": "other"}}),
            ("velto-manager", {"build": bad}),
            ("velto-cli", {"target": 2}),
            ("velto-gui", {"finder": False}),
            ("velto-gui", {"cpu": 0x1000007}),
        ]:
            with self.subTest(name=name, options=options):
                self.programs[name].write_bytes(executable(name, **options))
                with self.assertRaises(ValueError):
                    self.package()
                self.assertFalse(self.app.exists())
                self.programs[name].write_bytes(executable(name))
        self.programs["velto-manager"].unlink()
        with self.assertRaises(FileNotFoundError):
            self.package()
        self.assertFalse(self.app.exists())

    def test_refuses_existing_output_and_unexpected_files_or_links(self):
        self.package()
        with self.assertRaisesRegex(ValueError, "new .app"):
            self.package()
        contents = self.app / "Contents"
        extra = contents / "MacOS/velto_vst3.dll"
        extra.write_bytes(b"unexpected")
        with self.assertRaisesRegex(ValueError, "layout"):
            mac.verify(self.app)
        extra.unlink()
        path = contents / "MacOS/velto-manager"
        path.unlink()
        path.symlink_to(self.programs["velto-manager"])
        with self.assertRaisesRegex(ValueError, "regular executable"):
            mac.verify(self.app)
        path.unlink()
        path.write_bytes(executable("velto-manager") + b"changed")
        path.chmod(0o755)
        with self.assertRaisesRegex(ValueError, "hash mismatch"):
            mac.verify(self.app)

    def test_changed_document_preference_or_translation_fails_verification(self):
        self.package()
        contents = self.app / "Contents"
        plist = contents / "Info.plist"
        original = plist.read_bytes()
        info = plistlib.loads(original)
        info["CFBundleDocumentTypes"][0]["LSHandlerRank"] = "Owner"
        plist.write_bytes(plistlib.dumps(info))
        with self.assertRaises(ValueError):
            mac.verify(self.app)
        plist.write_bytes(original)
        zh = contents / "Resources/zh-Hans.lproj/InfoPlist.strings"
        zh.write_bytes(plistlib.dumps(mac.localized("en")))
        with self.assertRaisesRegex(ValueError, "zh-Hans"):
            mac.verify(self.app)

    def test_cargo_reports_must_identify_one_complete_locked_build(self):
        messages = [
            dict(reason="build-script-executed", package_id="path+file:///protocol#velto-protocol@0.1.0",
                 env=[["VELTO_COMMIT", "abc12345"], ["VELTO_BUILD_ID", BUILD.identity],
                      ["VELTO_BUILT_AT", BUILD.built_at]]),
            dict(reason="build-script-executed", package_id="path+file:///ui#velto-ui@0.1.0",
                 out_dir=str(self.root)),
        ]
        for name, (folder, crate) in mac.PROGRAMS.items():
            messages.append(dict(reason="compiler-artifact", target=dict(name=name, kind=["bin"]),
                                 executable=str(self.programs[name]), package_id=f"path+file:///{folder}#{crate}@0.1.0",
                                 manifest_path=str(mac.ROOT / folder / "Cargo.toml")))
        messages.append(dict(reason="build-finished", success=True))
        with patch("subprocess.run") as run:
            run.return_value.stdout = b"\n".join(json.dumps(m).encode() for m in messages)
            self.assertEqual(mac.compile_programs(False), (BUILD, self.programs, self.icon))
            run.assert_called_once()
            command = run.call_args.args[0]
            self.assertEqual(command[:2], ["cargo", "build"])
            self.assertIn("--locked", command)
            self.assertIn("--offline", command)
        mixed = deepcopy(messages)
        mixed[2]["package_id"] = "path+file:///ui#velto-ui@0.2.0"
        for invalid in [messages[:-1], messages[:-2] + messages[-1:], messages[:3] + messages[2:], mixed]:
            with self.assertRaises(ValueError):
                mac.artifacts(invalid)


if __name__ == "__main__":
    unittest.main()
