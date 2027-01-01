"""Review and publish opaque binary fixtures without loading or executing them."""

from contextlib import redirect_stderr, redirect_stdout
import hashlib
import io
import json
from pathlib import Path
import struct
import sys
import tempfile
import unittest
from unittest.mock import patch

import packages


PACKAGE = "org.velto.rust_demo"
READ = ("--allow", "project.read")
LIBRARY = "libvelto_extension_example.dylib" if sys.platform == "darwin" else "velto_extension_example.dll"
MODES = {
    "wasm": ("velto_extension_example.wasm", (), "Community default"),
    "native": (LIBRARY, ("--allow-native",), "inside the engine"),
    "process": ("velto-extension-process.exe", ("--allow-process",), "operating system access"),
}


def sha(data):
    return hashlib.sha256(data).hexdigest()


def dylib(name=b"/usr/lib/libSystem.B.dylib"):
    # Header and load commands only. No executable segments or extension code.
    header = struct.pack("<8I", 0xFEEDFACF, 0x0100000C, 0, 6, 2, 88, 0, 0)
    build = struct.pack("<6I", 0x32, 24, 1, 0, 0, 0)
    library = struct.pack("<6I40s", 0x0C, 64, 24, 0, 0, 0, name)
    return header + build + library


class RustPackageTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        # macOS may spell the test's temporary root through the /var symlink.
        root = Path(temp.name).resolve(strict=True)
        self.store = root / "local store"
        self.trusted = self.store / "trusted.json"
        self.source = root / "incoming"
        (self.source / "bin").mkdir(parents=True)
        self.manifest = self.source / "trusted.json"

    def cli(self, *args, error=None):
        argv = ["--root", str(self.store), *map(str, args)]
        with redirect_stdout(io.StringIO()) as out, redirect_stderr(io.StringIO()) as err:
            if error is None:
                packages.main(argv)
                return json.loads(out.getvalue())
            with self.assertRaises(SystemExit) as caught:
                packages.main(argv)
            self.assertNotEqual(caught.exception.code, 0)
            self.assertIn(error, err.getvalue())

    def action(self, runtime="wasm", version="1.0.0", package=PACKAGE):
        path = "bin/" + MODES[runtime][0]
        data = dylib() if path.endswith(".dylib") else b"\x00\xff\x80\r\n" + runtime.encode()
        (self.source / path).write_bytes(data)
        return {
            "id": "user.rust_demo", "name": "Demo", "description": "Read a project title",
            "permissions": ["project.read"], "path": path, "sha256": sha(data),
            "rust": {"id": package, "version": version, "abi": 1, "runtime": runtime},
        }

    def write(self, *entries):
        raw = b"\xef\xbb\xbf" + json.dumps({"actions": entries}, indent=2).encode() + b"\r\n"
        self.manifest.write_bytes(raw)
        return ("--approve", sha(raw))

    def snapshot(self):
        return {p.name: p.read_bytes() for p in self.store.iterdir()}

    def check(self, result):
        checked = self.cli("check", "--show-manifest")
        self.assertEqual(checked["manifest"], str(self.trusted))
        self.assertEqual(checked["trusted_sha256"], sha(self.trusted.read_bytes()))
        self.assertEqual(checked["trusted_sha256"], result["trusted_sha256"])
        self.assertEqual(checked["actions"], json.loads(self.trusted.read_bytes())["actions"])
        return checked["actions"]

    def test_review_copy_disable_reapprove_and_uninstall_each_runtime(self):
        for runtime, (filename, flags, warning) in MODES.items():
            with self.subTest(runtime=runtime):
                action = self.action(runtime)
                other = dict(action, id="user.second", permissions=["selection.read"], expose_to_mcp=True)
                approval = self.write(action, other)
                review = self.cli("inspect", self.manifest)
                self.assertEqual(review["sha256"], approval[1])
                self.assertIn(warning, review["risk"])
                self.assertEqual(review["permissions"], ["project.read", "selection.read"])
                self.assertTrue(review["expose_to_mcp"])
                install = ("install", PACKAGE, "1.0.0", self.manifest, *approval, *READ)
                self.cli(*install, *flags, "--allow-mcp", error="--allow")
                self.cli(*install, *flags, "--allow", "selection.read", error="--allow-mcp")
                grants = ("--allow", "selection.read", "--allow-mcp")
                if flags:
                    self.cli(*install, *grants, error=flags[0])
                else:
                    for extra in ("--allow-native", "--allow-process"):
                        self.cli(*install, *grants, extra, error=extra)
                installed = self.cli(*install, *grants, *flags)
                self.assertNotEqual(installed["trusted_sha256"], review["sha256"])
                copied = self.store / (action["sha256"] + Path(filename).suffix)
                self.assertEqual(self.check(installed), [dict(a, path=copied.name) for a in (action, other)])
                source = self.source / action["path"]
                self.assertEqual(copied.read_bytes(), source.read_bytes())
                source.unlink()
                self.manifest.unlink()
                self.assertEqual(self.check(self.cli("disable", PACKAGE)), [])
                record, = self.cli("list")
                self.assertFalse(record["enabled"])
                self.assertEqual(record["risk"], review["risk"])
                self.assertEqual(record["sha256"], review["sha256"])
                self.cli("enable", PACKAGE, "--approve", installed["trusted_sha256"],
                         *READ, *grants, *flags, error="SHA-256")
                enable = ("enable", PACKAGE, *approval, *READ, *grants)
                if flags:
                    self.cli(*enable, error=flags[0])
                self.assertEqual(self.cli(*enable, *flags)["trusted_sha256"], installed["trusted_sha256"])
                self.assertEqual(self.check(self.cli("uninstall", PACKAGE)), [])
                self.assertFalse(copied.exists())

    def test_runtime_upgrade_needs_fresh_review_and_exact_risk_confirmation(self):
        old = self.write(self.action())
        self.cli("install", PACKAGE, "1.0.0", self.manifest, *old, *READ)
        self.cli("disable", PACKAGE)
        for runtime, version, wrong in (("native", "2.0.0", "--allow-process"),
                                        ("process", "3.0.0", "--allow-native")):
            before = self.snapshot()
            action = self.action(runtime, version)
            approval = self.write(action)
            flags = MODES[runtime][1]
            upgrade = ("upgrade", PACKAGE, version, self.manifest, *READ)
            self.cli(*upgrade, *old, *flags, error="SHA-256")
            self.cli(*upgrade, *approval, error=flags[0])
            self.cli(*upgrade, *approval, wrong, *flags, error=wrong)
            self.assertEqual(self.snapshot(), before)
            entries = self.check(self.cli(*upgrade, *approval, *flags))
            if runtime == "native":
                self.assertEqual(entries, [])
                self.assertFalse(list(self.store.glob("*.wasm")))
                self.cli("enable", PACKAGE, *approval, *READ, *flags)
            else:
                self.assertEqual(entries[0]["rust"], action["rust"])
                self.assertFalse(list(self.store.glob("*" + Path(LIBRARY).suffix)))
            old = approval
        # A new version may use the same content-addressed executable.
        same = self.write(self.action("process", "3.1.0"))
        self.cli("upgrade", PACKAGE, "3.1.0", self.manifest, *same, *READ, "--allow-process")
        self.assertEqual(len(list(self.store.glob("*.exe"))), 1)

    def test_macos_dylib_rejects_foreign_or_malformed_images_and_local_imports(self):
        data = dylib()
        packages.validate_dylib(data)
        for n in range(len(data)):
            with self.subTest(length=n), self.assertRaises(ValueError):
                packages.validate_dylib(data[:n])
        for offset, value in ((0, 0xCAFEBABE), (4, 0x01000007), (8, 2), (12, 2), (12, 8),
                              (16, 1), (16, 0xFFFFFFFF), (20, 0xFFFFFFFF), (32, 0x25),
                              (36, 16), (36, 23), (40, 2), (52, 1), (56, 0x32),
                              (60, 0), (60, 0xFFFFFFFF), (64, 23), (64, 64)):
            changed = bytearray(data)
            struct.pack_into("<I", changed, offset, value)
            with self.subTest(offset=offset, value=value), self.assertRaises(ValueError):
                packages.validate_dylib(changed)
        for name in (b"@rpath/other.dylib", b"/usr/lib/../local/lib/other.dylib",
                     b"/System/LibraryExtra/other.dylib", b"/usr/lib/" + b"a" * 31):
            with self.subTest(name=name), self.assertRaisesRegex(ValueError, "system libraries"):
                packages.validate_dylib(dylib(name))

    @patch.dict(packages.RUST_SUFFIX, native=".dylib")
    def test_macos_dylib_store_requires_native_grants_and_rechecks_disabled_copies(self):
        action = dict(self.action("native"), path="bin/demo.dll", sha256=sha(dylib()))
        self.write(action)
        self.cli("inspect", self.manifest, error=".dylib")
        action["path"] = "bin/demo.dylib"
        binary = self.source / action["path"]
        binary.write_bytes(b"MZ")
        self.write(dict(action, sha256=sha(b"MZ")))
        self.cli("inspect", self.manifest, error="Mach-O")
        binary.write_bytes(dylib())
        self.write(dict(action, rust={**action["rust"], "allow_native": True}))
        self.cli("inspect", self.manifest, error="Expected Rust")
        approval = self.write(action)
        install = ("install", PACKAGE, "1.0.0", self.manifest, *approval, *READ)
        self.cli(*install, error="--allow-native")
        installed = self.cli(*install, "--allow-native")
        copy = self.store / (action["sha256"] + ".dylib")
        self.assertEqual(self.check(installed), [dict(action, path=copy.name)])
        self.assertEqual(copy.read_bytes(), dylib())
        self.cli("disable", PACKAGE)
        copy.write_bytes(dylib() + b"changed")
        self.cli("enable", PACKAGE, *approval, *READ, "--allow-native", error="SHA-256")
        copy.write_bytes(b"MZ")
        self.cli("check", error="Mach-O")
        self.assertEqual(json.loads(self.trusted.read_bytes())["actions"], [])

    def test_rust_identity_bounds_and_disabled_ownership(self):
        name = "1A_" + "x" * 93
        version = "4294967295.0.1"
        action = self.action(package=name, version=version)
        approval = self.write(action)
        for wrong_id, wrong_version in ((PACKAGE, version), (name, "1.0.0")):
            self.cli("install", wrong_id, wrong_version, self.manifest, *approval, *READ,
                     error="must match")
        self.cli("install", name, version, self.manifest, *approval, *READ)
        self.cli("disable", name)
        before = self.snapshot()
        second = dict(self.action(), id="user.another")
        approval = self.write(second)
        self.cli("install", PACKAGE, "1.0.0", self.manifest, *approval, *READ,
                 error="multiple packages")
        approval = self.write(self.action("native"))
        self.cli("install", PACKAGE, "1.0.0", self.manifest, *approval, *READ, "--allow-native",
                 error="already belongs")
        self.assertEqual(self.snapshot(), before)

    def test_reject_invalid_metadata_paths_and_self_approval(self):
        action = self.action()
        for key, values in {
            "id": ("", "_bad", ".bad", "-bad", "a" * 97, "a/b", "naïve", 1),
            "version": ("01.2.3", "1.2", "1.0.4294967296", "1.2.3-dev", 1),
            "runtime": ("dll", "WASM", None, []), "abi": (True, 1.0, 2, None),
            "allow_native": (True,), "approve": (True,),
        }.items():
            for value in values:
                with self.subTest(key=key, value=value):
                    self.write(dict(action, rust={**action["rust"], key: value}))
                    with self.assertRaises(ValueError):
                        packages.inspect(self.manifest)
        for change in (
            {"rust": None}, {"rust": {}}, {"permissions": []}, {"permissions": ["files.execute"]},
            {"permissions": ["project.read", "project.read"]},
            {"edits": []}, {"sha256": None}, {"allow_process": True}, {"approve_rust_extensions": True},
            *({"path": path} for path in ("../a.wasm", "a/../b.wasm", "a//b.wasm", "a\\b.wasm",
                                          "a.dll", "a.exe", "a.py", ".wasm", "/a.wasm", "C:a.wasm",
                                          "a:stream.wasm", "AUX.wasm", "dir./a.wasm")),
        ):
            with self.subTest(change=change):
                self.write(dict(action, **change))
                with self.assertRaises(ValueError):
                    packages.inspect(self.manifest)
        for key in ("path", "sha256", "permissions"):
            self.write({k: v for k, v in action.items() if k != key})
            with self.assertRaises(ValueError):
                packages.inspect(self.manifest)
        self.assertFalse(self.store.exists())

    def test_one_package_requires_one_identity_and_one_image(self):
        first = self.action()
        macro = {"name": "Macro", "description": "Set tempo", "permissions": ["project.write"],
                 "edits": [{"op": "set_tempo", "tempo": 100}]}
        for changed in (self.action(package="second"), self.action(version="1.0.1"), self.action("native"),
                        dict(first, path="another.wasm"), dict(first, sha256="0" * 64), macro):
            for entries in ((first, dict(changed, id="user.second")), (dict(changed, id="user.second"), first)):
                self.write(*entries)
                with self.assertRaisesRegex(ValueError, "must share"):
                    packages.inspect(self.manifest)

    def test_binary_limits_links_and_tampering_even_while_disabled(self):
        action = self.action()
        source = self.source / action["path"]
        data = source.read_bytes()
        approval = self.write(action)
        self.assertEqual(packages.BINARY_LIMIT, 64 * 1024 * 1024)
        with patch.object(packages, "BINARY_LIMIT", len(data)):
            for invalid, error in ((b"", "Empty Rust"), (data + b"!", "at most"),
                                   (data[::-1], "SHA-256")):
                source.write_bytes(invalid)
                self.cli("inspect", self.manifest, error=error)
            source.write_bytes(data)
            link = self.source / "linked"
            link.hardlink_to(source)
            self.cli("inspect", self.manifest, error="unlinked")
            link.unlink()
            self.cli("install", PACKAGE, "1.0.0", self.manifest, *approval, *READ)
        self.cli("disable", PACKAGE)
        image = self.store / (action["sha256"] + ".wasm")
        image.write_bytes(data[::-1])
        damaged = self.snapshot()
        self.cli("check", "--show-manifest", error="SHA-256")
        self.cli("enable", PACKAGE, *approval, *READ, error="SHA-256")
        self.assertEqual(self.snapshot(), damaged)
        image.unlink()
        self.cli("check", error="Missing installed Rust binary")

    def test_combined_store_includes_scripts_and_macros_and_preserves_failed_publication(self):
        script = b"def run(ctx): return 1\n"
        (self.source / "simple.py").write_bytes(script)
        approval = self.write(
            {"id": "user.py", "name": "Script", "description": "Return one",
             "path": "simple.py", "sha256": sha(script)},
            {"id": "user.macro", "name": "Macro", "description": "Set tempo",
             "permissions": ["project.write"], "edits": [{"op": "set_tempo", "tempo": 100}]},
        )
        install = ("install", "basic", "1.0.0", self.manifest, *approval, "--allow", "project.write")
        self.cli(*install, "--allow-native", error="--allow-native")
        basic = self.cli(*install)
        before = self.snapshot()
        approval = self.write(self.action())
        install = ("install", PACKAGE, "1.0.0", self.manifest, *approval, *READ)
        with patch.object(packages.os, "replace", side_effect=OSError("publish failed")):
            self.cli(*install, error="publish failed")
        self.assertEqual(self.snapshot(), before)
        combined = self.cli(*install)
        self.assertNotEqual(combined["trusted_sha256"], basic["trusted_sha256"])
        second = self.write(dict(self.action("process", package="other"), id="user.second"))
        result = self.cli("install", "other", "1.0.0", self.manifest, *second, *READ, "--allow-process")
        self.assertEqual({e["id"] for e in self.check(result)},
                         {"user.py", "user.macro", "user.rust_demo", "user.second"})
        summary = self.cli("check", "--show-manifest")
        self.assertEqual(summary["permissions"], ["project.read", "project.write"])
        self.assertFalse(summary["expose_to_mcp"])
        self.assertEqual(set(summary["rust_risks"]), {"wasm", "process"})
        self.assertEqual(self.cli("uninstall", "other")["trusted_sha256"], combined["trusted_sha256"])
        self.cli("uninstall", PACKAGE)
        self.assertEqual(self.snapshot(), before)


if __name__ == "__main__":
    unittest.main()
