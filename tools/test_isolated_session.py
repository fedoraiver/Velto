"""Check disposable package fixtures and managed stdio framing without starting Velto."""
from io import StringIO
import json
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import MagicMock, patch

# Importing the integration helpers must not run cargo metadata in this suite.
with patch.dict(os.environ, CARGO_TARGET_DIR=os.environ.get("CARGO_TARGET_DIR") or "target"):
    import isolated_session
    import managed_session_tests as managed
    from isolated_session import ROOT, package_fixture, package_members, session, working_source


class TestPrograms(unittest.TestCase):
    @patch("isolated_session.subprocess.run")
    def test_cargo_selects_packages_and_reports_binary_targets(self, run):
        expected = {"velto-ui": "velto-gui", "velto": "velto-cli",
                    "velto-engine": "velto-engine", "velto-manager": "velto-manager"}
        artifacts = [
            {"reason": "compiler-artifact", "profile": {"test": True},
             "target": {"kind": ["bin"], "name": name}, "executable": name + "-hash"}
            for name in expected.values()
        ]
        run.return_value.stdout = "\n".join(map(json.dumps, artifacts))
        programs = isolated_session.test_programs.__wrapped__()
        args = run.call_args.args[0]
        self.assertCountEqual([arg for flag, arg in zip(args, args[1:]) if flag == "-p"], expected)
        self.assertEqual(programs, {pkg: name + "-hash" for pkg, name in expected.items()})
        run.return_value.stdout = json.dumps(artifacts[1])
        with self.assertRaisesRegex(RuntimeError, "velto-ui"):
            isolated_session.test_programs.__wrapped__(("velto-ui",))


class PackageFixtures(unittest.TestCase):
    def test_factory_archive_round_trip(self):
        factory = ROOT / "assets/templates/Sketch.veltopack"
        files = package_members(factory)
        with TemporaryDirectory() as tmp:
            path = package_fixture(Path(tmp) / "copy.veltopack", files["project.velto"])
            self.assertEqual(path.read_bytes(), factory.read_bytes())

    def test_exclusive_creation_and_private_source(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            source = managed.SOURCE.replace("\n", "\r\n").encode()
            path = package_fixture(root / "test.veltopack", source)
            with self.assertRaises(FileExistsError):
                package_fixture(path, b"replacement")
            with patch("isolated_session.socket.socket", side_effect=AssertionError), self.assertRaises(ValueError):
                with session(root / "test.velto"):
                    self.fail("Unexpected loose project session")
            private = working_source(path)
            self.assertEqual(private, root / "test.veltopack.workspace/files/project.velto")
            private.parent.mkdir(parents=True)
            private.write_bytes(b"external edit")
            self.assertEqual(package_members(path), {"project.velto": source})

    def test_member_order_and_integrity(self):
        with TemporaryDirectory() as tmp:
            source = managed.SOURCE.replace("track keys", 'media voice "Media/voice.wav" 2\ntrack keys')
            path = package_fixture(Path(tmp) / "test.veltopack", source.encode(),
                                   members={"Media/voice.wav": b"marker"})
            files = package_members(path)
            self.assertEqual(list(files), ["Media/voice.wav", "project.velto"])
            self.assertEqual(files["Media/voice.wav"], b"marker")
            damaged = bytearray(path.read_bytes())
            damaged[-33] ^= 1
            path.write_bytes(damaged)
            with self.assertRaisesRegex(ValueError, "checksum"):
                package_members(path)


class ManagedStdio(unittest.TestCase):
    @patch("managed_session_tests.subprocess.run")
    def test_manager_request_uses_one_json_line(self, run):
        run.return_value.stdout = '{"ok":true,"result":{"sessions":[]}}\n'
        self.assertEqual(managed.sessions(), [])
        self.assertEqual(run.call_args.args[0],
                         [managed.BIN / ("velto-manager" + managed.EXE), "--request"])
        options = run.call_args.kwargs
        line, = options["input"].splitlines()
        self.assertEqual(json.loads(line), {"op": "list_sessions"})
        self.assertTrue(options["input"].endswith("\n"))
        if os.name == "nt":
            self.assertEqual(options["creationflags"], subprocess.CREATE_NO_WINDOW)
        run.return_value.stdout = '{"ok":true,\n"result":{"sessions":[]}}\n'
        with self.assertRaisesRegex(AssertionError, "one Manager response line"):
            managed.sessions()

    @patch("managed_session_tests.subprocess.Popen")
    def test_session_uses_managed_cli(self, launch):
        child = MagicMock(stdin=StringIO(), stdout=StringIO('{"ok":true,"result":{}}\n'))
        child.wait.return_value = 0
        launch.return_value.__enter__.return_value = child
        with managed.client("session") as call:
            self.assertEqual(launch.call_args.args[0],
                             [managed.BIN / ("velto-cli" + managed.EXE), "session", "--manager"])
            self.assertEqual(call("list_sessions"), {})

    def test_headless_claim_uses_a_new_absolute_package(self):
        case = managed.ManagedSessions()
        with TemporaryDirectory() as tmp:
            case.root = Path(tmp).resolve()
            case.settings = case.root / "prefs.json"
            case.existing = {}
            path = case.root / "Owned.veltopack"

            def create(op, **fields):
                self.assertEqual(op, "open_session")
                self.assertEqual(fields, dict(project=str(path), create=True, desktop=False,
                                              settings=str(case.settings), claim_owner=True))
                package_fixture(path, managed.SOURCE.encode())
                return dict(ok=True, result=dict(session_id="s", project=str(path), reused=False,
                                                 desktop=False, port=1234, pid=1, build={},
                                                 credential="a" * 64))

            with patch.object(managed, "manage", side_effect=create) as request, \
                    patch.object(case, "addCleanup") as cleanup:
                row = case.open_project(path, create=True, claim_owner=True)
                self.assertEqual(managed.take_credential(row), "a" * 64)
                cleanup.assert_called_once_with(case.close_project, path, "s")
                with self.assertRaises(AssertionError):
                    case.open_project(path, create=True, claim_owner=True)
                request.assert_called_once()

    def test_private_credential_is_removed_before_comparing_participants(self):
        row = {"credential": "a" * 64, "role": "viewer"}
        self.assertEqual(managed.take_credential(row), "a" * 64)
        self.assertEqual(row, {"role": "viewer"})
        for invalid in (None, "A" * 64, "a" * 63):
            with self.assertRaises(AssertionError):
                managed.take_credential({"credential": invalid})

    def test_mcp_refresh_after_each_bind_and_unbind(self):
        tools = [
            {"name": name, "inputSchema": {"properties": {}}}
            for name in ("list_sessions", "open_session", "show_session", "close_session")
        ]
        tools.append({"name": "bind_session", "inputSchema": {
            "properties": {"credential": {"writeOnly": True}}}})
        bound = tools + [
            {"name": name, "inputSchema": {"required": ["session_id"]}}
            for name in ("get", "get_context", "list_participants", "follow_selection",
                         "set_participant")
        ]
        replies = []

        def response(request_id, result):
            replies.append({"id": request_id, "result": result})

        def success(request_id, value):
            body = json.dumps({"ok": True, "result": value})
            response(request_id, {"isError": False, "content": [{"text": body}]})

        response(1, {})
        response(2, {"tools": tools})
        for request_id, sid in ((3, "a"), (5, "b"), (7, "b")):
            success(request_id, {"session_id": sid})
            replies.append({"method": "notifications/tools/list_changed"})
            if request_id != 7:
                response(request_id + 1, {"tools": bound})
        success(8, {"session_id": "a"})
        child = MagicMock(stdin=StringIO(), stdout=StringIO("".join(
            json.dumps(item) + "\n" for item in replies)))
        child.wait.return_value = 0
        with patch("managed_session_tests.subprocess.Popen") as launch:
            launch.return_value.__enter__.return_value = child
            with managed.client("mcp") as call:
                self.assertEqual(launch.call_args.args[0],
                                 [managed.BIN / ("velto-cli" + managed.EXE), "mcp", "--manager"])
                for sid in ("a", "b"):
                    self.assertEqual(call("bind_session", session_id=sid, actor="Same")["session_id"], sid)
                call("unbind_session", session_id="b")
                self.assertEqual(call("get", session_id="a")["session_id"], "a")


if __name__ == "__main__":
    unittest.main()
