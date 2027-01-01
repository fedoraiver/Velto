"""Exercise local package management in temporary directories, without playback."""

from contextlib import redirect_stderr, redirect_stdout
import hashlib
import io
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import unittest
from unittest.mock import patch

import packages
from isolated_session import BIN, EXE


ROOT = Path(__file__).resolve().parents[1]
TOOL = ROOT / "tools" / "packages.py"
CLI = BIN / ("velto-cli" + EXE)
ENGINE = BIN / ("velto-engine" + EXE)
GRANTS = ("--allow", "selection.read", "--allow", "project.write", "--allow-mcp")


def sha(data):
    return hashlib.sha256(data).hexdigest()


class PackageTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.cwd = Path(temp.name)
        self.store = self.cwd / "local store"
        self.trusted = self.store / "trusted.json"
        self.source = self.cwd / "incoming"
        self.source.mkdir()
        self.manifest = self.source / "trusted.json"
        self.script = self.source / "probe.py"
        self.script.write_bytes(b"def run(ctx):\r\n    return {'revision': ctx.revision}\r\n")
        self.example = {
            "id": "user.probe", "name": "Probe", "description": "Check discovery",
            "permissions": ["selection.read", "project.write"], "expose_to_mcp": True,
            "path": "probe.py", "sha256": sha(self.script.read_bytes()),
            "inputSchema": {"type": "object", "properties": {}},
        }
        self.write(self.example)
        self.install = ("install", "notes", "1.0.0", self.manifest)

    def cli(self, *args, error=None):
        with redirect_stdout(io.StringIO()) as out, redirect_stderr(io.StringIO()) as err:
            argv = ["--root", str(self.store), *map(str, args)]
            if error is not None:
                with self.assertRaises(SystemExit) as caught:
                    packages.main(argv)
                self.assertNotEqual(caught.exception.code, 0)
                self.assertIn(error, err.getvalue())
            else:
                packages.main(argv)
                return json.loads(out.getvalue())

    def approval(self):
        return ("--approve", sha(self.manifest.read_bytes()), *GRANTS)

    def write(self, *actions):
        self.manifest.write_bytes(json.dumps({"actions": actions}).encode())

    def snapshot(self):
        return {p.name: p.read_bytes() for p in self.store.iterdir()}

    def installed(self):
        return json.loads(self.trusted.read_bytes())["actions"]

    def test_review_and_lifecycle(self):
        review = self.cli("inspect", self.manifest)
        self.assertFalse(self.store.exists())
        self.assertEqual(review["sha256"], sha(self.manifest.read_bytes()))
        self.assertEqual(review["actions"], [self.example])
        self.assertEqual(review["permissions"], ["project.write", "selection.read"])
        self.assertTrue(review["expose_to_mcp"])
        self.cli(*self.install, *self.approval())
        action, = self.installed()
        copied = self.store / action.pop("path")
        self.assertEqual(copied.read_bytes(), self.script.read_bytes())
        self.assertEqual(dict(action, path=self.example["path"]), self.example)
        self.cli("disable", "notes")
        self.assertEqual(self.installed(), [])
        marker = self.cwd / "ran"
        self.script.write_bytes(f"from pathlib import Path\nPath({str(marker)!r}).touch()\n".encode())
        self.write(dict(self.example, sha256=sha(self.script.read_bytes())))
        self.cli("upgrade", "notes", "1.10.0", self.manifest, *self.approval())
        self.assertEqual(self.installed(), [])
        self.assertFalse(copied.exists())
        record, = self.cli("list")
        self.assertEqual((record["id"], record["version"], record["enabled"]), ("notes", "1.10.0", False))
        self.assertEqual(record["sha256"], sha(self.manifest.read_bytes()))
        self.cli("upgrade", "notes", "1.9.0", self.manifest, *self.approval(), error="newer")
        approval = self.approval()
        shutil.rmtree(self.source)
        self.cli("enable", "notes", *approval)
        self.assertEqual(self.installed()[0]["sha256"], record["actions"][0]["sha256"])
        self.assertEqual(self.cli("check"), {"verified": 1})
        self.assertFalse(marker.exists())
        self.cli("uninstall", "notes")
        self.assertEqual(self.cli("list"), [])
        self.assertEqual(self.installed(), [])
        self.assertFalse(list(self.store.glob("*.py")))

    def test_grants_require_exact_local_confirmation(self):
        approval = self.approval()
        for path in ("settings.json", "project.velto"):
            (self.cwd / path).write_text(json.dumps({"approve": approval, "permissions": GRANTS}))
        self.cli(*self.install, error="--approve")
        self.cli(*self.install, "--approve", "wrong", *GRANTS, error="SHA-256")
        self.cli(*self.install, *approval[:-1], error="--allow-mcp")
        self.cli(*self.install, *approval[:2], error="--allow")
        self.cli(*self.install, *approval, "--allow", "ui.write", error="--allow")
        self.write(dict(self.example, name="Changed after review"))
        self.cli(*self.install, *approval, error="SHA-256")
        self.cli(*self.install, *self.approval())
        self.cli("disable", "notes")
        before = self.snapshot()
        self.cli("enable", "notes", *self.approval()[:2], error="--allow")
        self.write(dict(self.example, permissions=["project.write", "ui.write"]))
        self.cli("upgrade", "notes", "2.0.0", self.manifest, *self.approval(), error="--allow")
        self.assertEqual(self.snapshot(), before)

    def test_recovery_requires_an_explicit_backup_read_grant(self):
        grants = ["actions.invoke", "files.write", "backups.read"]
        self.write(dict(self.example, permissions=grants, expose_to_mcp=False))
        approval = self.approval()[:2]
        self.cli(*self.install, *approval, "--allow", "files.write", "--allow", "actions.invoke",
                 error="--allow")
        self.cli(*self.install, *approval, *(v for p in grants for v in ("--allow", p)))
        self.assertEqual(self.installed()[0]["permissions"], grants)

    def test_project_writes_do_not_grant_purge(self):
        grants = ["project.read", "project.write", "actions.invoke", "backups.read", "resources.purge"]
        self.write(dict(self.example, permissions=grants, expose_to_mcp=False))
        approval = self.approval()[:2]
        self.cli(*self.install, *approval, *(v for p in grants[:-1] for v in ("--allow", p)),
                 error="--allow")
        self.cli(*self.install, *approval, *(v for p in grants for v in ("--allow", p)))
        self.assertEqual(self.installed()[0]["permissions"], grants)

    def test_plugin_permissions_do_not_approve_editor_access(self):
        grants = ["plugins.read", "plugins.write", "windows.control"]
        self.write(dict(self.example, permissions=grants, expose_to_mcp=False))
        approval = self.approval()[:2]
        self.cli(*self.install, *approval, "--allow", "plugins.read", "--allow", "plugins.write",
                 error="--allow")
        self.cli(*self.install, *approval, *(v for p in grants for v in ("--allow", p)))
        self.assertEqual(self.installed()[0]["permissions"], grants)

    def test_keyboard_and_internal_midi_are_independent_grants(self):
        grants = ["ui.write", "keyboard.write", "midi.write"]
        self.write(dict(self.example, permissions=grants, expose_to_mcp=False))
        approval = self.approval()[:2]
        self.cli(*self.install, *approval, "--allow", "ui.write", error="--allow")
        self.cli(*self.install, *approval, *(v for p in grants for v in ("--allow", p)))
        self.assertEqual(self.installed()[0]["permissions"], grants)

    def test_conflicts_include_disabled_packages(self):
        self.cli(*self.install, *self.approval())
        self.cli("disable", "notes")
        before = self.snapshot()
        self.cli(*self.install, *self.approval(), error="already installed")
        self.cli("install", "other", "1.0.0", self.manifest, *self.approval(), error="already belongs")
        self.cli("install", "../bad", "1.0.0", self.manifest, *self.approval(), error="package ID")
        self.write(self.example, self.example)
        self.cli("inspect", self.manifest, error="duplicate action")
        self.assertEqual(self.snapshot(), before)

    def test_mix_snapshots_macro_is_an_offline_project_edit(self):
        macro = {"id": "user.mix", "name": "Mix", "description": "Recall a saved mix",
                 "permissions": ["project.write"],
                 "edits": [{"op": "edit_mix_snapshot", "action": "recall", "id": "room"}]}
        self.assertEqual(packages.actions(json.dumps({"actions": [macro]})), [macro])
        for invalid in [dict(macro, permissions=[]), dict(macro, edits=[dict(macro["edits"][0], revision=1)])]:
            with self.assertRaisesRegex(ValueError, "Invalid macro"):
                packages.actions(json.dumps({"actions": [invalid]}))

    def test_modulation_and_vca_macros_require_project_write(self):
        for edit in [{"op": "edit_modulation", "modulation": {"nodes": [], "connections": []}},
                     {"op": "edit_vca", "action": "create", "id": "g", "name": "Kit"}]:
            macro = {"id": "user.mixer", "name": "Mixer", "description": "Edit mixer controls",
                     "permissions": ["project.write"], "edits": [edit]}
            self.assertEqual(packages.actions(json.dumps({"actions": [macro]})), [macro])
            for invalid in [dict(macro, permissions=["project.read"]),
                            dict(macro, edits=[dict(edit, revision=1)])]:
                with self.assertRaisesRegex(ValueError, "Invalid macro"):
                    packages.actions(json.dumps({"actions": [invalid]}))

    def test_parameter_macro_and_track_version_manifest_edits(self):
        control = {"op": "edit_parameter_macro", "change": {"action": "add", "id": "space", "name": "Space"}}
        version = {"op": "edit_track_version", "track": "keys", "action": "create", "name": "Alternate"}
        tempo = {"op": "set_tempo", "tempo": 90}
        macro = {"id": "user.edit", "name": "Edit", "description": "Edit the project",
                 "permissions": ["project.write"]}

        def read(entry):
            return packages.actions(json.dumps({"actions": [entry]}))

        for edit in [control, version]:
            entry = dict(macro, edits=[edit])
            self.assertEqual(read(entry), [entry])
            for invalid in [dict(entry, permissions=["actions.invoke"]), dict(entry, edits=[dict(edit, revision=1)])]:
                with self.assertRaisesRegex(ValueError, "Invalid macro"):
                    read(invalid)
        batch = dict(macro, edits=[version, tempo])
        self.assertEqual(read(batch), [batch])
        for edits in [[control, tempo], [version, control], [control, control]]:
            with self.assertRaisesRegex(ValueError, "separately"):
                read(dict(macro, edits=edits))

    def test_shared_script_and_macro(self):
        self.cli(*self.install, *self.approval())
        self.write(dict(self.example, id="user.other"))
        self.cli("install", "other", "1.0.0", self.manifest, *self.approval())
        self.assertEqual(len(list(self.store.glob("*.py"))), 1)
        self.cli("uninstall", "notes")
        self.assertEqual(self.installed()[0]["id"], "user.other")
        macro = {"id": "user.macro", "name": "Macro", "description": "Save the ID and set the tempo",
                 "permissions": ["project.write"],
                 "edits": [{"op": "persist_project_id"}, {"op": "set_tempo", "tempo": 120}]}
        self.write(macro)
        self.cli("install", "tempo", "1.0.0", self.manifest, "--approve", sha(self.manifest.read_bytes()),
                 "--allow", "project.write")
        self.assertIn(macro, self.installed())
        self.cli("uninstall", "other")
        self.assertEqual(self.installed(), [macro])
        self.assertEqual(self.cli("check"), {"verified": 1})

    def test_handler_must_stay_inside_package(self):
        outside = self.cwd / "outside.py"
        outside.write_bytes(self.script.read_bytes())
        for path in ("../outside.py", str(outside), "/outside.py", r"..\outside.py",
                     "C:outside.py", "//server/share/file.py", "a/../file.py",
                     "a//file.py", "other:stream.py", "con.py", "folder./file.py"):
            with self.subTest(path=path):
                self.write(dict(self.example, path=path))
                with self.assertRaisesRegex(ValueError, "Unsafe script path"):
                    packages.inspect(self.manifest)
        self.write(self.example)
        self.script.unlink()
        self.script.hardlink_to(outside)
        self.cli(*self.install, *self.approval(), error="unlinked")
        self.assertEqual(outside.read_bytes(), self.script.read_bytes())

    def test_linked_directory_is_rejected(self):
        folder = self.source / "linked"
        if os.name == "nt":
            import _winapi
            _winapi.CreateJunction(str(self.cwd), str(folder))
        else:
            folder.symlink_to(self.cwd, target_is_directory=True)
        try:
            (self.cwd / "outside.py").write_bytes(self.script.read_bytes())
            self.write(dict(self.example, path="linked/outside.py"))
            self.cli(*self.install, *self.approval(), error="reparse points")
            self.assertFalse(self.trusted.exists())
        finally:
            if os.name == "nt":
                folder.rmdir()
            else:
                folder.unlink()

    def test_mouse_and_snap_conditions_keep_their_operand_types(self):
        rule = "mouseTarget == note && snap_mode == 'relative' && snap && !snap_bypassed"
        self.write(dict(self.example, when=rule))
        self.cli(*self.install, *self.approval())
        self.assertEqual(self.installed()[0]["when"], rule)
        for invalid in ("mouseTarget", "!snap_mode", "snap == relative", "snap_bypassed != 'false'"):
            with self.subTest(rule=invalid):
                self.write(dict(self.example, when=invalid))
                self.cli("inspect", self.manifest, error="Invalid condition")

    def test_invalid_manifests_and_limits(self):
        for change in (
            {"id": "velto.play"}, {"name": None}, {"when": "!unknown"},
            {"when": "playing || (grid == NaN)"}, {"when": "panel"},
            {"permissions": ["files.execute"]}, {"permissions": "project.write"},
            {"expose_to_mcp": 1}, {"sha256": "X" * 64}, {"timeout_ms": True},
            {"inputSchema": {"type": "array"}}, {"edits": [{}]}, {"approve": True},
        ):
            with self.subTest(change=change):
                self.write(dict(self.example, **change))
                with self.assertRaises(ValueError):
                    packages.inspect(self.manifest)
        for raw in (b'{"actions":[],"actions":[]}', b'{"actions":[]}', b"\xff",
                    b" " * (512 * 1024 + 1)):
            self.manifest.write_bytes(raw)
            with self.assertRaises(ValueError):
                packages.inspect(self.manifest)
        for data in (b"\xff", b"\x00", b"#" * (256 * 1024 + 1)):
            self.script.write_bytes(data)
            self.write(dict(self.example, sha256=sha(data)))
            with self.assertRaises(ValueError):
                packages.inspect(self.manifest)

    def test_nested_source_and_undeclared_files(self):
        folder = self.source / "subdirectory"
        folder.mkdir()
        (folder / "probe.py").write_bytes(self.script.read_bytes())
        (folder / "extra.py").write_bytes(b"raise SystemExit(1)")
        self.write(dict(self.example, path="subdirectory/probe.py", permissions=[], expose_to_mcp=False))
        grant = ("--approve", sha(self.manifest.read_bytes()))
        self.cli(*self.install, *grant, "--allow-mcp", error="--allow-mcp")
        self.cli(*self.install, *grant)
        self.assertEqual(len(list(self.store.glob("*.py"))), 1)
        self.assertFalse((self.store / "subdirectory").exists())
        script = self.store / self.installed()[0]["path"]
        script.unlink()
        self.cli("check", error="Missing installed script")

    def test_failed_initial_publication_leaves_no_managed_files(self):
        with patch.object(packages.os, "replace", side_effect=OSError("publish failed")):
            self.cli(*self.install, *self.approval(), error="publish failed")
        self.assertEqual(self.snapshot(), {})
        self.cli(*self.install, *self.approval())
        self.assertEqual(self.cli("check"), {"verified": 1})

    def test_aggregate_limits_checked_before_publish(self):
        self.write(dict(self.example, description="x" * 270000))
        self.cli(*self.install, *self.approval())
        before = self.snapshot()
        self.write(dict(self.example, id="user.other", description="x" * 270000))
        self.cli("install", "other", "1.0.0", self.manifest, *self.approval(), error="512 KiB")
        self.write(*(dict(self.example, id=f"user.test{i}") for i in range(128)))
        self.cli("install", "other", "1.0.0", self.manifest, *self.approval(), error="128 installed")
        self.assertEqual(self.snapshot(), before)

    def test_tampering_fails_closed(self):
        self.cli(*self.install, *self.approval())
        before = self.snapshot()
        self.script.write_bytes(self.script.read_bytes() + b"\n")
        self.cli("upgrade", "notes", "2.0.0", self.manifest, *self.approval(), error="SHA-256")
        self.assertEqual(self.snapshot(), before)
        self.cli("disable", "notes")
        for path in self.store.iterdir():
            with self.subTest(path=path):
                original = path.read_bytes()
                path.write_bytes(original + b" ")
                damaged = self.snapshot()
                self.cli("check", error="Package error")
                self.cli("enable", "notes", *self.approval(), error="Package error")
                self.assertEqual(self.snapshot(), damaged)
                path.write_bytes(original)
        self.assertEqual(self.cli("check"), {"verified": 1})

    def test_concurrent_writer_and_failed_publication(self):
        self.cli(*self.install, *self.approval())
        lock = self.store / ".lock"
        lock.touch()
        self.cli("disable", "notes", error="locked")
        lock.unlink()
        for disabled in (False, True):
            if disabled:
                self.cli("disable", "notes")
            before = self.snapshot()
            records, files = packages.load(self.store)
            self.script.write_bytes(b"# Updated handler\n")
            self.write(dict(self.example, sha256=sha(self.script.read_bytes())))
            source, incoming = packages.inspect(self.manifest)
            records["notes"].update(version="2.0.0", manifest=source)
            new = packages.snapshot(records, files | incoming)
            with patch.object(packages.os, "replace", side_effect=OSError("publish failed")):
                with self.assertRaisesRegex(OSError, "publish failed"):
                    packages.publish(self.store, files, new)
            self.assertEqual(self.snapshot(), before)
            self.assertEqual(self.cli("check"), {"verified": 1})

    def test_external_change_during_staging_is_preserved(self):
        self.cli(*self.install, *self.approval())
        records, old = packages.load(self.store)
        records["notes"]["enabled"] = False
        new = packages.snapshot(records, old)
        self.trusted.write_bytes(b"external change")
        changed = self.snapshot()
        with self.assertRaisesRegex(ValueError, "changed during update"):
            packages.publish(self.store, old, new)
        self.assertEqual(self.snapshot(), changed)

    @unittest.skipUnless(ENGINE.is_file() and CLI.is_file(), "Build velto-engine and velto-cli first")
    def test_engine_discovery_and_revocation_without_execution(self):
        def command(*args):
            call = subprocess.run([sys.executable, "-I", "-S", TOOL, "--root", self.store.name, *args],
                                  cwd=self.cwd, capture_output=True, timeout=30)
            self.assertEqual(call.returncode, 0, call.stderr)
            return json.loads(call.stdout)

        relative = self.manifest.relative_to(self.cwd)
        review = command("inspect", relative)
        command("install", "notes", "1.0.0", relative, "--approve", review["sha256"], *GRANTS)
        project = self.cwd / "test.veltopack"
        with project.open("xb") as copy:
            copy.write((ROOT / "assets/templates/Sketch.veltopack").read_bytes())
        original = project.read_bytes()
        settings = self.cwd / "settings.json"
        with socket.socket() as probe:
            probe.bind(("127.0.0.1", 0))
            port = ["--port", str(probe.getsockname()[1])]

        def wait_for(expected):
            deadline = time.monotonic() + 15
            while True:
                self.assertIsNone(server.poll(), "Temporary engine exited")
                reply = subprocess.run([CLI, *port, "describe"], cwd=self.cwd,
                                       capture_output=True, timeout=10)
                if reply.returncode == 0:
                    tools = json.loads(reply.stdout)["result"]["extensions"]
                    builtins = {"keyboard.activate_layer", "keyboard.create_layer",
                                "keyboard.bind", "midi.play_note", "midi.cancel"}
                    self.assertTrue(builtins <= {t["name"] for t in tools})
                    if {t["name"]: t["description"] for t in tools
                            if t["name"].startswith("user.")} == expected:
                        return
                self.assertLess(time.monotonic(), deadline, reply)
                time.sleep(0.1)

        with subprocess.Popen([ENGINE, project, *port, "--settings", settings,
                               "--actions", self.trusted], cwd=self.cwd) as server:
            try:
                wait_for({self.example["id"]: self.example["description"]})
                response = subprocess.run([CLI, *port, "list_capabilities"], cwd=self.cwd,
                                          capture_output=True, timeout=10, check=True)
                capabilities = json.loads(response.stdout)["result"]
                self.assertEqual(set(capabilities["permissions"]), packages.PERMISSIONS)
                # Exercise every advertised key with an operand of its protocol type.
                values = {"panel": "piano", "window": "main", "tool": "draw", "grid": "0.5",
                          "mouseTarget": "note", "snap_mode": "relative"}
                for key in capabilities["conditions"]:
                    packages.condition(f"{key} == {values[key]}" if key in values else key)
                self.write(dict(self.example, description="Updated action",
                                when="notesSelected && (!playing || panel == 'piano')"
                                     " && mouseTarget == note && snap_mode == relative"
                                     " && snap && !snap_bypassed"))
                command("upgrade", "notes", "2.0.0", relative, *self.approval())
                updated = {self.example["id"]: "Updated action"}
                wait_for(updated)
                command("disable", "notes")
                wait_for({})
                command("enable", "notes", *self.approval())
                wait_for(updated)
                command("uninstall", "notes")
                wait_for({})
                self.assertEqual(project.read_bytes(), original)
                self.assertEqual(list(self.store.glob("*.py")), [])
            finally:
                server.kill()


if __name__ == "__main__":
    unittest.main()
