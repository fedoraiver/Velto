"""Test adapter metadata and local approval using only temporary files and mock IDs."""

from contextlib import redirect_stderr, redirect_stdout
import hashlib
import io
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

import adapters


ROOT = Path(__file__).resolve().parents[1]
EXAMPLES = ROOT / "examples" / "adapters"
MACROS = EXAMPLES / "mock-macros.json"
STATE = EXAMPLES / "offline" / "adapter.json"
PARTS = EXAMPLES / "host-parts.json"
INSTANCE = {
    "format": "vst3", "class_id": "0123456789abcdef0123456789abcdef",
    "version": "2.0.0", "instance_id": "track.1.slot.4",
}


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def approval(path, *permissions):
    return ["--approve", sha(path), *(arg for p in permissions for arg in ("--allow", p))]


class AdapterTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.cwd = Path(temp.name)
        self.store = self.cwd / "private store"
        self.index = self.store / "adapters.json"
        self.path = self.cwd / "incoming.json"
        self.manifest = json.loads(MACROS.read_bytes())

    def cli(self, *args, error=None):
        argv = ["--root", str(self.store), *map(str, args)]
        with redirect_stdout(io.StringIO()) as out, redirect_stderr(io.StringIO()) as err:
            if error is not None:
                with self.assertRaises(SystemExit) as caught:
                    adapters.main(argv)
                self.assertNotEqual(caught.exception.code, 0)
                self.assertIn(error, err.getvalue())
                return
            adapters.main(argv)
            return json.loads(out.getvalue())

    def write(self, **changes):
        self.path.write_bytes(json.dumps(dict(self.manifest, **changes)).encode())

    def register(self, path=MACROS):
        return self.cli("register", path, *approval(path, "plugins.load"))

    def match(self, **changes):
        return adapters.match(self.store, **dict(INSTANCE, **changes))

    def test_host_match_pins_the_complete_manifest_and_binary(self):
        path = EXAMPLES / "host-range.json"
        self.register(path)
        args = ["match", "--format", "vst3", "--class-id", INSTANCE["class_id"],
                "--version", "1.2.3", "--instance-id", "fx"]
        target = ["--module-id", "module", "--fingerprint", "a" * 64]
        plain = self.cli(*args)
        self.assertEqual(self.cli(*args, *target), {
            "version": 1, "module_id": "module", "fingerprint": "a" * 64, "binding": plain,
        })
        for invalid in [target[:2], target[2:], [*target[:-1], "short"],
                        [*target, "--parameter-id", "trim"], [*target, "--failed"]]:
            self.cli(*args, *invalid, error="complete adapter match")

    def fallback(self, reason, **changes):
        self.assertEqual(self.match(**changes), {
            "interface": "standard", "instance_id": changes.get("instance_id", INSTANCE["instance_id"]),
            "reason": reason,
        })

    def test_host_parts_require_approval_and_pin_both_routes_to_one_instance(self):
        review = self.cli("inspect", PARTS)
        self.assertEqual(review["permissions"], ["plugins.load"])
        self.cli("register", PARTS, *approval(PARTS), error="--allow")
        self.fallback("not_registered", version="1.2.3")
        self.register(PARTS)
        plan = self.cli("match", "--format", "vst3", "--class-id", INSTANCE["class_id"],
                        "--version", "1.2.3", "--instance-id", "fx",
                        "--module-id", "fixture", "--fingerprint", "a" * 64)
        binding = plan["binding"]
        self.assertEqual(binding["instance_id"], "fx")
        self.assertEqual(binding["sha256"], sha(PARTS))
        self.assertEqual(binding["parameters"], review["manifest"]["parameters"])
        self.assertEqual([(p["source"], p["part"]) for p in binding["parameters"]], [
            (42, {"id": "piano", "midi_channel": 7, "output": 1}),
            (43, {"id": "bass", "midi_channel": 1, "output": 2}),
        ])
        for op in ("automate", "realtime"):
            self.fallback("unsupported_operation", version="1.2.3", parameter_id="bass.level",
                          operation=op)
        self.cli("disable", binding["adapter_id"])
        self.fallback("disabled", version="1.2.3")

    def test_host_parts_reject_invalid_or_ambiguous_routes_and_unsupported_fields(self):
        manifest = json.loads(PARTS.read_bytes())
        piano, bass = manifest["parameters"]
        route = bass["part"]
        for part in (None, {}, dict(route, track="low"), dict(route, id="a.b"),
                     dict(route, id="a" * 124), dict(route, id="piano"),
                     dict(route, midi_channel=7), dict(route, output=1),
                     *(dict(route, **{key: value}) for key in ("midi_channel", "output")
                       for value in (0, 17, True, 1.5))):
            with self.subTest(part=part), self.assertRaises(ValueError):
                adapters.review(json.dumps(dict(manifest, parameters=[piano, dict(bass, part=part)])))
        for change in (dict(source=42), dict(source=0xFFFFFFFF), dict(provider="midi_cc"),
                       dict(type="integer"), dict(undoable=False), dict(automatable=True),
                       dict(min=-1e308, max=1e308)):
            with self.subTest(change=change), self.assertRaises(ValueError):
                adapters.review(json.dumps(dict(manifest, parameters=[piano, dict(bass, **change)])))
        with self.assertRaisesRegex(ValueError, "declarative"):
            adapters.review(json.dumps(dict(manifest, path="handler.py", sha256="a" * 64,
                                            permissions=["plugins.load", "code.run"])))
        with self.assertRaisesRegex(ValueError, "declarative"):
            adapters.review(json.dumps(dict(manifest, key_map={"keys": []})))
        controls = [dict(piano, id=f"piano.{i}", source=i) for i in range(65)]
        with self.assertRaisesRegex(ValueError, "64 fields"):
            adapters.review(json.dumps(dict(manifest, parameters=controls)))
        unbounded = {k: v for k, v in bass.items() if k not in ("min", "max")}
        for other in (unbounded, self.manifest["parameters"][0]):
            with self.subTest(other=other), self.assertRaises(ValueError):
                adapters.review(json.dumps(dict(manifest, parameters=[piano, other])))
        # Two different ParamIDs may describe the same part, including a read-only field.
        other = dict(bass, part=piano["part"], id="piano.tone", writable=False, undoable=False)
        adapters.review(json.dumps(dict(manifest, parameters=[piano, other])))

    def test_key_map_discovery_is_data_only_and_preserves_instance(self):
        mapping = {"keys": [{"midi": 0, "name": "Short", "keyswitch": True},
                            {"midi": 127, "color": [10, 20, 30], "comment": "Accent"}]}
        self.write(parameters=[], permissions=[], key_map=mapping)
        self.cli("register", self.path, *approval(self.path))
        for instance in ("synth_1", "synth_2"):
            match = self.match(instance_id=instance)
            self.assertEqual(match["key_map"], mapping)
            self.assertEqual(match["instance_id"], instance)
            self.assertEqual(match["permissions"], [])
        self.fallback("unknown_version", version="9.9.9")
        self.cli("disable", self.manifest["id"])
        self.fallback("disabled")

    def test_key_map_review_rejects_malformed_entries_and_commands(self):
        for item in ({"midi": True, "name": "Pad"}, {"midi": 128, "name": "Pad"},
                     {"midi": 1, "keyswitch": False}, {"midi": 1, "keyswitch": 1},
                     {"midi": 1, "color": [1, 2, 300]}, {"midi": 1, "command": "run"},
                     {"midi": 1, "comment": "a\nb"}, {"midi": 1, "name": " "},
                     {"midi": 2, "name": "Duplicate"}):
            with self.subTest(item=item), self.assertRaises(ValueError):
                adapters.review(json.dumps(dict(self.manifest, key_map={
                    "keys": [{"midi": 2, "name": "Bell"}, item]})))

    def test_isolated_cli_uses_caller_paths_and_returns_json(self):
        def isolated(*args):
            result = subprocess.run(
                [sys.executable, "-I", "-S", ROOT / "tools" / "adapters.py",
                 "--root", self.store.name, *args],
                cwd=self.cwd, capture_output=True, timeout=20,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            return json.loads(result.stdout)

        self.write()
        (self.cwd / "packages.py").write_bytes(b"raise SystemExit(3)")
        review = isolated("inspect", self.path.name)
        self.assertFalse(self.store.exists())
        self.assertEqual(review["sha256"], sha(self.path))
        self.assertEqual(review["manifest"], self.manifest)
        isolated("register", self.path.name, "--approve", review["sha256"], "--allow", "plugins.load")
        args = [arg for k, v in INSTANCE.items() for arg in ("--" + k.replace("_", "-"), v)]
        self.assertEqual(isolated("match", *args), self.match())
        self.assertEqual(isolated("match", *args, "--failed"), self.match(failed=True))
        self.assertEqual(isolated("match", *args, "--parameter-id", "expression", "--operation", "read"),
                         self.match(parameter_id="expression", operation="read"))

    def test_lifecycle_preserves_disabled_state_and_rechecks_approval(self):
        self.register()
        self.cli("disable", "demo.macros")
        self.fallback("disabled")
        self.cli("register", MACROS, *approval(MACROS, "plugins.load"), error="already registered")
        self.write(version="1.10.0")
        grants = approval(self.path, "plugins.load")
        update = ("update", "demo.macros", self.path)
        before = self.index.read_bytes()
        self.cli(*update, *approval(MACROS, "plugins.load"), error="SHA-256")
        self.cli(*update, *grants[:2], error="--allow")
        self.cli("update", "demo.other", self.path, *grants, error="registered adapter ID")
        self.assertEqual(self.index.read_bytes(), before)
        self.cli(*update, *grants)
        record, = self.cli("list")
        self.assertFalse(record["enabled"])
        self.assertEqual(record["manifest"]["version"], "1.10.0")
        self.assertEqual(record["sha256"], sha(self.path))
        self.write(version="1.9.0")
        self.cli(*update, *approval(self.path, "plugins.load"), error="newer")
        self.path.unlink()
        self.cli("enable", "demo.macros", *grants[:2], error="--allow")
        self.cli("enable", "demo.macros", *approval(MACROS, "plugins.load"), error="SHA-256")
        self.fallback("disabled")
        self.cli("enable", "demo.macros", *grants)
        self.assertEqual(self.match()["adapter_version"], "1.10.0")
        self.assertEqual(self.cli("check"), {"verified": 1})
        self.cli("revoke", "demo.macros")
        self.assertEqual(self.cli("list"), [])
        self.fallback("not_registered")

    def test_project_layout_and_manifest_cannot_grant_permissions(self):
        for name in ("project.velto", "settings.json", "layout.json", "panel.json"):
            (self.cwd / name).write_bytes(json.dumps({
                "approve": sha(MACROS), "permissions": ["plugins.load"], "enabled": True,
            }).encode())
        self.fallback("not_registered")
        self.assertFalse(self.store.exists())
        self.cli("register", MACROS, error="--approve")
        self.cli("register", MACROS, "--approve", "bad", "--allow", "plugins.load", error="SHA-256")
        self.cli("register", MACROS, *approval(MACROS, "plugins.load", "plugins.load"), error="--allow")
        self.cli("register", MACROS, *approval(MACROS, "plugins.load", "code.run"), error="--allow")
        self.write(approve=sha(MACROS))
        self.cli("inspect", self.path, error="manifest fields")
        self.assertFalse(self.index.exists())

    def test_distinct_grants_and_inert_pinned_handler(self):
        script = self.cwd / "handler.py"
        script.write_bytes(b"raise SystemExit('Handler executed')\r\n")
        preset = dict(json.loads(STATE.read_bytes())["parameters"][0], provider="preset_file")
        window = dict(preset, provider="window", id="editor", source="editor.curve")
        grants = ["code.run", "files.read", "files.write", "plugins.load", "windows.control"]
        self.manifest.update(path="handler.py", sha256=sha(script), parameters=[preset, window],
                             permissions=grants)
        for permission in grants:
            with self.subTest(missing=permission):
                partial = [p for p in grants if p != permission]
                self.write(permissions=partial)
                self.cli("inspect", self.path, error="permissions")
                self.write()
                self.cli("register", self.path, *approval(self.path, *partial), error="--allow")
        self.cli("register", self.path, *approval(self.path, *grants))
        self.assertEqual(list(self.store.iterdir()), [self.index])
        self.assertEqual(self.match()["permissions"], sorted(grants))
        self.assertNotIn("script", self.match())
        script.write_bytes(b"# replaced")
        self.cli("inspect", self.path, error="SHA-256")
        script.unlink()
        self.assertEqual(self.cli("check"), {"verified": 1})
        self.cli("revoke", "demo.macros")
        self.assertNotIn(b"Handler executed", self.index.read_bytes())

    def test_class_version_and_instance_have_distinct_roles(self):
        self.register()
        before = self.index.read_bytes()
        first = self.match()
        second = self.match(instance_id="track.2.slot.1", format="VST3", version="2.0.1")
        self.assertEqual(first["adapter_id"], "demo.macros")
        self.assertEqual(first["sha256"], sha(MACROS))
        self.assertEqual(first["format"], "vst3")
        self.assertEqual(first["class_id"], INSTANCE["class_id"].upper())
        self.assertEqual(first["plugin_version"], INSTANCE["version"])
        self.assertEqual(first["registry_sha256"], sha(self.index))
        self.assertEqual(second, dict(first, instance_id="track.2.slot.1", plugin_version="2.0.1"))
        self.fallback("invalid_instance", instance_id="")
        self.fallback("unsupported_plugin", class_id="demo.macros")
        self.fallback("unsupported_plugin", format="au")
        self.fallback("not_registered", class_id="1" * 32)
        for version in ("2.0.2", "2.0", "2.0.0-beta", "*", "", None):
            self.fallback("unknown_version", version=version)
        self.fallback("adapter_failed", failed=True)
        self.assertEqual(self.index.read_bytes(), before)

    def test_conflict_cannot_be_resolved_by_order_or_parameter(self):
        self.register()
        self.manifest["target"].update(class_id=INSTANCE["class_id"], versions=["2.0.0"])
        self.write(id="demo.other", parameters=self.manifest["parameters"][1:])
        self.register(self.path)
        self.fallback("conflict", parameter_id="brightness")
        self.assertEqual(self.match(version="2.0.1")["adapter_id"], "demo.macros")
        self.cli("disable", "demo.macros")
        self.assertEqual(self.match()["adapter_id"], "demo.other")
        self.fallback("disabled", version="2.0.1")
        self.cli("revoke", "demo.other")
        self.fallback("disabled")

    def test_mock_macro_and_cc_capabilities(self):
        self.register()
        for operation in ("read", "write", "automate", "realtime", "undo"):
            param, = self.match(parameter_id="brightness", operation=operation)["parameters"]
            self.assertEqual((param["provider"], param["source"], param["unit"]), ("macro", "macro.1", "%"))
        cc, = self.match(parameter_id="expression", operation="write")["parameters"]
        self.assertEqual((cc["provider"], cc["source"]), ("midi_cc", 11))
        for operation in ("read", "undo"):
            self.fallback("unsupported_operation", parameter_id="expression", operation=operation)
        self.fallback("unknown_parameter", parameter_id="missing")
        self.fallback("invalid_operation", operation="write")
        self.fallback("invalid_operation", parameter_id="expression", operation="execute")

    def test_provider_specific_metadata_and_read_only_permissions(self):
        template = dict(id="mode", provider="vst3", source=17, type="enum", choices=["a", "b"],
                        readable=True, writable=False, undoable=False, automatable=False, realtime=False)
        preset = dict(template, id="label", provider="preset_file", source="label", type="string")
        del preset["choices"]
        vendor = dict(preset, id="flag", provider="vendor_api", source="flag", type="boolean")
        self.write(parameters=[template, vendor, preset], permissions=["plugins.load", "files.read"])
        self.cli("register", self.path, *approval(self.path, "plugins.load", "files.read"))
        for param in (template, vendor, preset):
            self.assertEqual(self.match(parameter_id=param["id"], operation="read")["parameters"], [param])
            self.fallback("unsupported_operation", parameter_id=param["id"], operation="write")

    def test_mock_structured_state_stays_with_caller(self):
        self.register(STATE)
        plugin = {"class_id": "FEDCBA9876543210FEDCBA9876543210", "version": "3.1.0"}
        mix, = self.match(**plugin, parameter_id="mix", operation="realtime")["parameters"]
        self.assertEqual((mix["provider"], mix["source"]), ("vst3", 42))
        self.fallback("unknown_version", class_id=plugin["class_id"], version="3.1.1",
                      parameter_id="modules.order", operation="write")
        snapshot = {"lfoPoints": [[0, 0.5], [1, 1]], "moduleOrder": ["a", "b"], "opaque": b"\xff"}
        proposed = {"lfoPoints": [[0, 1], [1, 0]], "moduleOrder": ["b", "a"]}
        draft = snapshot.copy()
        for key, kind, source in (("lfo.points", "curve", "lfoPoints"),
                                  ("modules.order", "array", "moduleOrder")):
            for operation in ("read", "write", "undo"):
                param, = self.match(**plugin, parameter_id=key, operation=operation)["parameters"]
                self.assertEqual((param["provider"], param["type"], param["source"]),
                                 ("plugin_state", kind, source))
                if operation == "write":
                    draft[param["source"]] = proposed[source]
            for operation in ("automate", "realtime"):
                self.fallback("unsupported_operation", **plugin, parameter_id=key, operation=operation)
        self.assertEqual(draft, {**proposed, "opaque": b"\xff"})
        result = self.match(**plugin, failed=True)
        self.assertEqual(result["interface"], "standard")
        self.assertEqual(result["reason"], "adapter_failed")
        self.assertEqual(snapshot, {"lfoPoints": [[0, 0.5], [1, 1]], "moduleOrder": ["a", "b"],
                                    "opaque": b"\xff"})

    def test_reject_invalid_manifests_and_unsafe_paths(self):
        target = self.manifest["target"]
        param = self.manifest["parameters"][0]
        for change in (
            {"id": "../demo"}, {"id": None}, {"version": "1.1"}, {"enabled": True},
            {"target": dict(target, format="other")}, {"target": dict(target, instance_id="x")},
            {"target": dict(target, class_id="0" * 32)}, {"target": dict(target, class_id="My synth")},
            {"target": dict(target, versions=["*"])}, {"target": dict(target, versions=[])},
            {"target": dict(target, versions=["1.0.0", "1.0.0"])},
            {"permissions": ["unknown"]}, {"permissions": ["plugins.load", "plugins.load"]},
            {"parameters": [param, param]}, {"parameters": []}, {"parameters": [None]},
            {"path": "../x.py", "sha256": "a" * 64, "permissions": ["plugins.load", "code.run"]},
            {"path": "x.py"}, {"path": "x.py", "sha256": "a"},
        ):
            with self.subTest(change=change):
                self.write(**change)
                with self.assertRaises(ValueError):
                    adapters.inspect(self.path)
        for invalid in (b'{"id":1,"id":2}', b"\xff", b" " * (512 * 1024 + 1)):
            self.path.write_bytes(invalid)
            with self.assertRaises(ValueError):
                adapters.inspect(self.path)

    def test_reject_impossible_capabilities_and_constraints(self):
        param = self.manifest["parameters"][0]
        for change in (
            {"id": ""}, {"provider": ["macro"]}, {"provider": "unknown"},
            {"source": ""}, {"type": "unknown"}, {"readable": 1}, {"automatable": False},
            {"writable": False, "undoable": False}, {"readable": False},
            {"provider": "plugin_state"}, {"provider": "window"}, {"provider": "vendor_api"},
            {"provider": "preset_file", "automatable": False, "realtime": False, "undoable": False},
            {"provider": "midi_cc", "source": 128}, {"provider": "vst3", "source": True},
            {"type": "array"}, {"type": "enum", "choices": ["a", "a"]},
            {"min": 100}, {"max": False}, {"min": float("nan")}, {"unit": 0},
        ):
            with self.subTest(change=change):
                self.write(parameters=[dict(param, **change)])
                with self.assertRaises(ValueError):
                    adapters.inspect(self.path)

    def test_tampering_fails_closed_and_blocks_publication(self):
        self.register()
        original = self.index.read_bytes()
        for damaged in (original + b" ", original.replace(b'"enabled":true', b'"enabled":false'),
                        b'{"adapters":[]}', b"\xff"):
            with self.subTest(prefix=damaged[:24]):
                self.index.write_bytes(damaged)
                self.fallback("store_error")
                self.cli("disable", "demo.macros", error="Adapter error")
                self.assertEqual(self.index.read_bytes(), damaged)
        self.index.write_bytes(original)
        unexpected = self.store / "trusted.json"
        unexpected.write_bytes(b"{}")
        self.fallback("store_error")
        self.cli("check", error="dedicated adapter store")
        self.assertEqual(self.index.read_bytes(), original)

    def test_concurrent_and_failed_updates_preserve_previous_registration(self):
        self.register()
        original = self.index.read_bytes()
        lock = self.store / ".lock"
        lock.touch()
        self.fallback("store_busy")
        self.cli("disable", "demo.macros", error="locked")
        lock.unlink()
        self.write(version="1.1.0")
        with patch("os.replace", side_effect=OSError("publication failed")):
            self.cli("update", "demo.macros", self.path, *approval(self.path, "plugins.load"),
                     error="publication failed")
        self.assertEqual(self.index.read_bytes(), original)
        self.assertEqual(list(self.store.iterdir()), [self.index])
        self.assertEqual(self.match()["adapter_version"], "1.0.0")


if __name__ == "__main__":
    unittest.main()
