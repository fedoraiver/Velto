"""Exercise Windows desktop reopening with an isolated engine and a windowless stand-in.

Run with python tools/launcher_session_tests.py after building the workspace.
"""
import json
import mmap
import os
import shutil
import socket
import subprocess
import time
import unittest

from test_launcher import CURSOR_BUILD, WindowsFixture, write_json


class ReopenTests(WindowsFixture):
    def test_reopen_only_the_matching_live_session(self):
        from isolated_session import BIN

        engine = self.selected / "velto-engine.exe"
        cli = self.selected / "velto-cli.exe"
        manager = self.selected / "velto-manager.exe"
        for exe in (engine, cli, manager):
            shutil.copy2(BIN / exe.name, exe)

        def build_info(exe):
            return json.loads(subprocess.check_output(
                [exe, "--build-info"], timeout=10, creationflags=subprocess.CREATE_NO_WINDOW))

        metadata = build_info(engine)
        gui = BIN / "velto-gui.exe"
        for exe in (gui, cli, manager):
            self.assertEqual(metadata, build_info(exe), exe)
        with gui.open("rb") as binary, mmap.mmap(binary.fileno(), 0, access=mmap.ACCESS_READ) as contents:
            for marker in (b"Velto cursors", b"Edit cursor shape"):
                self.assertGreaterEqual(contents.find(marker), 0, f"Missing cursor editor text {marker!r}")
        write_json(self.root / "build-info" / CURSOR_BUILD["id"] / (gui.name + ".json"), metadata)
        # Both ends of the private pipe must run the same deployed engine image.
        self.resolve("deploy", metadata)
        engine = self.use / engine.name
        cli = self.use / cli.name
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        project = self.caller / "Session test.veltopack"
        other = self.caller / "Other.veltopack"
        settings = self.caller / "Test settings.json"
        from pathlib import Path
        source = (Path(__file__).resolve().parents[1] / "assets/templates/Sketch.veltopack").read_bytes()
        for path in (project, other):
            path.write_bytes(source)
        base = dict(Port=port, Project=str(project), Settings=str(settings), UseExisting=True)
        address = ["--port", str(port)]

        def launch(success, text, **changes):
            write_json(self.root / "arguments.json", {**base, **changes})
            result = self.run_powershell("launch")
            log = result.stdout + result.stderr
            self.assertEqual(result.returncode == 0, success, log)
            self.assertIn(text, log.lower(), log)
            self.assertIsNone(server.poll(), "Launcher interrupted the original engine")

        def status(op="status", **fields):
            reply = subprocess.run([cli, *address, op, "-"], capture_output=True,
                                   input=json.dumps(fields), encoding="utf8", timeout=10)
            self.assertEqual(reply.returncode, 0, reply.stdout + reply.stderr)
            return json.loads(reply.stdout)["result"]

        def markers():
            return {p for p in self.root.glob("desktop-*") if not p.suffix}

        def wait_for(predicate):
            until = time.monotonic() + 12
            while not predicate():
                self.assertIsNone(server.poll())
                self.assertLess(time.monotonic(), until, "Desktop stand-in did not respond")
                time.sleep(0.05)

        def close(marker):
            marker.with_suffix(".close").touch()
            wait_for(marker.with_suffix(".closed").exists)
            # The private pipe thread checks child exit every 400 ms.
            time.sleep(0.65)

        env = dict(os.environ, VELTO_TEST_FIXTURE=str(self.root))
        with subprocess.Popen([engine, project, *address, "--desktop", "--settings", settings],
                              cwd=self.caller, env=env, creationflags=subprocess.CREATE_NO_WINDOW) as server:
            try:
                wait_for(markers)
                original, = markers()
                state = status()
                self.assertEqual((state["engine_pid"], state["build"]), (server.pid, metadata))
                self.assertEqual(status("get")["build"], metadata)
                launch(True, "already open")
                self.assertEqual(markers(), {original})
                close(original)
                launch(False, "different project", Project=str(other))
                launch(False, "different settings", Settings=str(self.caller / "other.json"))
                launch(False, "different permissions", MediaDir=[str(self.caller)])
                self.assertEqual(markers(), {original})
                launch(True, "reopened")
                wait_for(lambda: len(markers()) > 1)
                reopened, = markers() - {original}
                self.assertEqual(status()["engine_pid"], server.pid)
                close(reopened)
                launch(False, "different project", Project=str(other))
                self.assertEqual(len(markers()), 2)
                self.assertEqual(status()["engine_pid"], server.pid)
            finally:
                (self.root / "done").touch()
                if server.poll() is None:
                    server.terminate()
        for path in (project, other):
            self.assertEqual(path.read_bytes(), source)
        self.cargo_calls(1)


if __name__ == "__main__":
    unittest.main()
