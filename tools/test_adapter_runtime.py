"""Silent checks for the local opt-in boundary. No plugin or MIDI endpoints."""

from argparse import Namespace
from copy import deepcopy
from pathlib import Path
import json
import subprocess
import sys
import tempfile
import threading
import unittest
from unittest.mock import patch

import adapter_runtime
import adapters
import packages

EXAMPLE = Path(__file__).resolve().parents[1] / "examples" / "adapters" / "controls"


class Runtime(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.dir = Path(temp.name)
        self.store = self.dir / "store"
        self.output = self.dir / "plan.json"
        self.manifest = self.dir / "adapter.json"
        self.handler = self.dir / "handler.py"
        self.preset = self.dir / "preset.json"
        for path in (self.manifest, self.handler, self.preset):
            path.write_bytes((EXAMPLE / path.name).read_bytes())
        self.spec = json.loads(self.manifest.read_bytes())
        self.args = Namespace(root=self.store, output=self.output, format="vst3", version="2.0.0",
                              instance_id="synth", class_id=self.spec["target"]["class_id"],
                              preset=self.preset, preset_sha256=packages.digest(self.preset.read_bytes()),
                              vendor=["voiceCount"], allow=self.spec["permissions"], timeout_ms=5000)
        self.install()

    def install(self, source=None):
        if source is not None:
            self.handler.write_bytes(source.encode())
            self.spec["sha256"] = packages.digest(self.handler.read_bytes())
            self.spec["version"] = "1.1.0"
            self.manifest.write_bytes(packages.encode(self.spec))
        self.args.approve = packages.digest(self.manifest.read_bytes())
        adapters.run(Namespace(root=self.store, command="update" if source else "register",
                               id=self.spec["id"], manifest=self.manifest,
                               approve=self.args.approve, allow=self.args.allow))

    def test_explicit_execution_only_uses_installed_bytes(self):
        self.handler.write_bytes(b"raise SystemExit()")
        self.manifest.unlink()
        (self.dir / "adapter_worker.py").write_bytes(b"raise SystemExit(1)")
        result = subprocess.run(
            [sys.executable, "-I", "-S", str(Path(adapters.__file__).resolve()),
             "--root", "store", "run", "--approve", self.args.approve,
             "--allow", "code.run", "--allow", "files.read", "--allow", "plugins.load",
             "--format", "vst3", "--class-id", self.args.class_id, "--version", "2.0.0",
             "--instance-id", "synth", "--vendor", "voiceCount", "--preset", "preset.json",
             "--preset-sha256", self.args.preset_sha256, "--output", "plan.json"],
            cwd=self.dir, capture_output=True, timeout=15)
        self.assertEqual(result.returncode, 0, result.stderr)
        raw = self.output.read_bytes()
        self.assertEqual(json.loads(result.stdout)["sha256"], packages.digest(raw))
        self.assertNotIn(b"def route", raw)
        self.assertNotIn(b"preset.json", raw)
        plan = json.loads(raw)
        routes = {r["key"]: r for r in plan["routes"]}
        self.assertEqual(routes["expression"]["cc"], list(reversed(range(128))))
        self.assertEqual(routes["level"]["write"], "level_macro")
        self.assertNotIn("level_macro", routes)
        self.assertEqual(plan["preset"]["values"], {"programNumber": 12})
        with self.assertRaises(FileExistsError):
            adapter_runtime.prepare(self.args)
        self.assertEqual(self.output.read_bytes(), raw)

    def test_recheck_approval_capabilities_and_scoped_preset_before_running(self):
        for changes in (dict(approve="0" * 64), dict(allow=["plugins.load", "code.run"]),
                        dict(allow=self.args.allow + ["files.write"]), dict(vendor=[]),
                        dict(vendor=["other"]), dict(version="2.0.1"), dict(preset=None),
                        dict(preset_sha256="1" * 64), dict(timeout_ms=0)):
            args = deepcopy(self.args)
            vars(args).update(changes)
            with self.subTest(changes=changes), patch.object(adapter_runtime, "worker") as run:
                with self.assertRaises(ValueError):
                    adapter_runtime.prepare(args)
                run.assert_not_called()
        self.preset.write_bytes(b'{"programNumber":11,"other":"hidden"}')
        self.args.preset_sha256 = packages.digest(self.preset.read_bytes())
        with self.assertRaisesRegex(ValueError, "declared preset"):
            adapter_runtime.prepare(self.args)
        self.assertFalse(self.output.exists())

    def test_handler_cannot_call_import_or_read_files(self):
        self.install("def route(key, operation):\n    return open('something').read()\n")
        with self.assertRaisesRegex(ValueError, "unsupported code"):
            adapter_runtime.prepare(self.args)
        self.assertFalse(self.output.exists())

    def test_window_requests_are_per_field_and_optional(self):
        self.spec["permissions"].append("windows.control")
        self.spec["parameters"].extend(
            dict(self.spec["parameters"][2], id=key, provider="window", source=key + "Slider")
            for key in ("depth", "width")
        )
        self.install(self.handler.read_text())
        args = deepcopy(self.args)
        with self.assertRaisesRegex(ValueError, "requested permission"):
            adapter_runtime.prepare(args)
        args.allow.remove("windows.control")
        with patch.object(adapter_runtime, "worker", wraps=adapter_runtime.worker) as run:
            adapter_runtime.prepare(args)
            self.assertNotIn("depth", run.call_args.args[0]["providers"])
        plan = json.loads(args.output.read_bytes())
        self.assertNotIn("windows", plan)
        self.assertFalse(any(row["key"] in ("depth", "width") for row in plan["routes"]))
        args.output = self.dir / "editor.json"
        args.window = [("depth", "read"), ("width", "read-write")]
        with self.assertRaisesRegex(ValueError, "requested permission"):
            adapter_runtime.prepare(args)
        args.allow.append("windows.control")
        result = adapter_runtime.prepare(args)
        plan = json.loads(args.output.read_bytes())
        self.assertEqual(plan["windows"], dict(args.window))
        self.assertEqual(result["windows"], plan["windows"])
        routes = {r["key"]: r for r in plan["routes"]}
        self.assertIsNone(routes["depth"]["write"])
        self.assertEqual(routes["width"]["write"], "width")

    def test_no_wildcards_aliases_or_implicit_window_permissions(self):
        self.spec["permissions"].append("windows.control")
        self.spec["parameters"].append(dict(self.spec["parameters"][2], id="depth",
                                            provider="window", source="depthSlider"))
        self.install(self.handler.read_text().replace('else key)', 'else "brightness" if key == "depth" else key)'))
        for requests in [[("*", "read")], [("brightness", "read")], [("depth", "write")],
                         [("depth", "read"), ("depth", "read-write")]]:
            self.args.window = requests
            with self.subTest(requests=requests), patch.object(adapter_runtime, "worker") as run:
                with self.assertRaisesRegex(ValueError, "distinct window field"):
                    adapter_runtime.prepare(self.args)
                run.assert_not_called()
        self.args.window = [("depth", "read")]
        with self.assertRaisesRegex(ValueError, "accessible control identity"):
            adapter_runtime.prepare(self.args)
        self.assertFalse(self.output.exists())

    def test_noninvertible_cc_is_not_an_offline_edit(self):
        self.install(self.handler.read_text().replace("127 - value", "value % 2"))
        with self.assertRaisesRegex(ValueError, "mapping failed"):
            adapter_runtime.prepare(self.args)
        self.assertFalse(self.output.exists())

    def test_cancel_timeout_and_disable_never_publish(self):
        token = threading.Event()
        token.set()
        with self.assertRaisesRegex(ValueError, "cancelled"):
            adapter_runtime.prepare(self.args, cancel=token)
        self.args.timeout_ms = 1
        with self.assertRaisesRegex(ValueError, "timed out"):
            adapter_runtime.prepare(self.args)
        self.args.timeout_ms = 5000
        original = adapter_runtime.worker

        def disable(*args):
            routes = original(*args)
            adapters.run(Namespace(root=self.store, command="disable", id=self.spec["id"]))
            return routes

        with patch.object(adapter_runtime, "worker", disable):
            with self.assertRaisesRegex(ValueError, "disabled or changed"):
                adapter_runtime.prepare(self.args)
        with self.assertRaisesRegex(ValueError, "unique enabled"):
            adapter_runtime.prepare(self.args)
        self.assertFalse(self.output.exists())

    def test_cancellation_during_worker_and_mutated_registry(self):
        token = threading.Event()
        original = subprocess.Popen

        def cancel(*args, **kwargs):
            child = original(*args, **kwargs)
            token.set()
            return child

        with patch.object(subprocess, "Popen", cancel):
            with self.assertRaisesRegex(ValueError, "cancelled"):
                adapter_runtime.prepare(self.args, cancel=token)
        index = self.store / "adapters.json"
        records = json.loads(index.read_bytes())["adapters"]
        records[self.spec["id"]]["script"] += "\n"
        index.write_bytes(adapters.snapshot(records)[adapters.INDEX])
        with self.assertRaisesRegex(ValueError, "unique enabled"):
            adapter_runtime.prepare(self.args)
        self.assertFalse(self.output.exists())


if __name__ == "__main__":
    unittest.main()
