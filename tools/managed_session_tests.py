"""Run python tools/managed_session_tests.py after building the Windows workspace.

Use only temporary packages. Never attach a desktop or start audio.
"""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import queue
import re
import subprocess
import tempfile
import threading
import time
import unittest

from isolated_session import BIN, EXE, ROOT, package_fixture, package_members, session, working_source


SOURCE = """velto 1 id managed_readers
title "Managed readers"
tempo 120
meter 4/4
bars 2
track keys "Keys"
end
track lead "Lead"
  clip a 1:1 motif
end
track bass "Bass"
  clip b 1:1 motif
end
pattern motif 1
end
finish
"""
ACTOR = "Reviewer"
TIMEOUT = 40
ENV = os.environ.copy()
ENV.pop("VELTO_MANAGER_TOKEN", None)


def check_reply(op, reply, error=None):
    if error is None and reply["ok"] is True:
        return reply["result"]
    if error and reply["ok"] is False and reply["code"] == error and reply["error"]:
        return
    raise AssertionError(f"{op} expected {error or 'success'}, got {reply.get('code')}")


def take_credential(row):
    secret = row.pop("credential", None)
    if not isinstance(secret, str) or not re.fullmatch("[0-9a-f]{64}", secret):
        raise AssertionError("Expected a private credential")
    return secret


def manage(op, **fields):
    process = subprocess.run(
        [BIN / ("velto-manager" + EXE), "--request"], cwd=ROOT, env=ENV,
        creationflags=subprocess.CREATE_NO_WINDOW if os.name == "nt" else 0,
        input=json.dumps(dict(op=op, **fields)) + "\n", capture_output=True,
        # A cold list must finish well before the manager's 30-second idle exit.
        encoding="utf-8", timeout=15 if op == "list_sessions" else TIMEOUT, check=True,
    )
    line = process.stdout.removesuffix("\n")
    if "\n" in line:
        raise AssertionError("Expected one Manager response line")
    return json.loads(line)


def sessions():
    return check_reply("list_sessions", manage("list_sessions"))["sessions"]


def local_path(value):
    # Rust's Windows canonical paths may include the verbatim prefix. Compare
    # paths lexically so discovery never opens files from other sessions.
    return Path(value.removeprefix("\\\\?\\"))


@contextmanager
def client(mode):
    """Keep one stdio process alive across discovery, binding and business calls."""
    with subprocess.Popen(
        [BIN / ("velto-cli" + EXE), mode, "--manager"], cwd=ROOT, env=ENV,
        creationflags=subprocess.CREATE_NO_WINDOW if os.name == "nt" else 0,
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, encoding="utf-8",
    ) as process:
        lines = queue.Queue()

        def drain():
            try:
                for line in process.stdout:
                    lines.put(line)
            finally:
                lines.put(None)

        threading.Thread(target=drain, daemon=True).start()

        def send(message):
            print(json.dumps(message), file=process.stdin, flush=True)

        def receive(label):
            try:
                line = lines.get(timeout=TIMEOUT)
            except queue.Empty:
                raise AssertionError(f"{mode} timed out during {label}") from None
            if not line:
                raise AssertionError(f"{mode} closed during {label}")
            return json.loads(line)

        request_id = 0

        def rpc(method, **params):
            nonlocal request_id
            request_id += 1
            send(dict(jsonrpc="2.0", id=request_id, method=method, params=params))
            response = receive(method)
            if response.get("id") != request_id or "result" not in response:
                raise AssertionError(f"Unexpected {method} reply: {response.get('error')}")
            return response["result"]

        def catalog():
            return {tool["name"]: tool["inputSchema"] for tool in rpc("tools/list")["tools"]}

        def call(op, *, error=None, **fields):
            if mode == "session":
                send(dict(op=op, **fields))
                return check_reply(op, receive(op), error)
            result = rpc("tools/call", name=op, arguments=fields)
            reply = json.loads(result["content"][0]["text"])
            if result["isError"] == reply["ok"]:
                raise AssertionError(f"Inconsistent MCP error flag for {op}")
            value = check_reply(op, reply, error)
            if op in ("bind_session", "unbind_session") and not error:
                if receive(op).get("method") != "notifications/tools/list_changed":
                    raise AssertionError("Expected MCP tool refresh after binding")
            if op == "bind_session" and not error:
                tools = catalog()
                for name in ("get", "get_context", "list_participants", "follow_selection",
                             "set_participant"):
                    if "session_id" not in tools[name]["required"]:
                        raise AssertionError(f"Missing session_id requirement for {name}")
                private = {"manage_session", "open_project", "save_copy", "new_project",
                           "execute_action", "control_plugin_host", "configure_audio"}
                if private.intersection(tools):
                    raise AssertionError("MCP advertised a privileged operation")
            return value

        try:
            if mode == "mcp":
                rpc("initialize", protocolVersion="2025-11-25", capabilities={},
                    clientInfo={"name": "managed-session-test", "version": "1"})
                send(dict(jsonrpc="2.0", method="notifications/initialized"))
                tools = catalog()
                if tools.keys() != {"list_sessions", "open_session", "show_session",
                                    "close_session", "bind_session"}:
                    raise AssertionError("Unexpected tools before binding")
                if {"settings", "media_dirs", "create", "claim_owner"}.intersection(
                        tools["open_session"]["properties"]):
                    raise AssertionError("Unexpected MCP grant or creation options")
                if not tools["bind_session"]["properties"]["credential"]["writeOnly"]:
                    raise AssertionError("Missing private credential annotation")
            yield call
        finally:
            try:
                process.stdin.close()
                if process.wait(timeout=10):
                    raise AssertionError(f"{mode} exited with {process.returncode}")
            finally:
                if process.poll() is None:
                    process.kill()  # Only this test's stdio child, never a managed engine.


@unittest.skipUnless(os.name == "nt", "Managed sessions require Windows")
class ManagedSessions(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory(prefix="Velto managed ")
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name).resolve()
        self.settings = self.root / "test settings.json"
        self.settings.write_text('{"language":"en"}', encoding="utf-8")
        self.existing = {row["session_id"]: local_path(row["project"]) for row in sessions()}

    def open_project(self, path, *, create, claim_owner=False):
        self.assertTrue(path.is_absolute() and path.is_relative_to(self.root))
        self.assertEqual(path.suffix, ".veltopack")
        self.assertFalse(path in self.existing.values(), "Project already has a session")
        self.assertEqual(path.exists(), not create)
        reply = manage("open_session", project=str(path), create=create, desktop=False,
                       settings=str(self.settings), claim_owner=claim_owner)
        row = check_reply("open_session", reply)
        sid = row["session_id"]
        self.assertTrue(isinstance(sid, str) and sid.strip() and sid not in self.existing)
        self.assertTrue(local_path(row["project"]) == path, "Manager returned another project")
        self.addCleanup(self.close_project, path, sid)
        self.assertTrue(path.is_file())
        self.assertFalse(row["reused"])
        self.assertEqual("credential" in row, claim_owner)
        self.assertFalse(row["desktop"])
        self.assertTrue(0 < row["port"] <= 65535 and row["pid"] > 0)
        self.assertIsInstance(row["build"], dict)
        self.assertFalse("token" in row)
        return row

    def close_project(self, path, sid):
        # EOF releases the participants asynchronously. Retry only a definite busy refusal.
        deadline = time.monotonic() + 15
        while True:
            rows = [r for r in sessions() if r["session_id"] == sid]
            self.assertTrue(len(rows) == 1 and local_path(rows[0]["project"]) == path,
                            "Refusing to close an unverified session")
            # A closing engine disappears from discovery before Windows releases
            # its workspace. Wait on the verified process, never a recycled PID.
            import _winapi
            handle = _winapi.OpenProcess(_winapi.SYNCHRONIZE, False, rows[0]["pid"])
            try:
                reply = manage("close_session", session_id=sid)
                if reply.get("code") != "busy" or time.monotonic() >= deadline:
                    check_reply("close_session", reply)
                    self.assertEqual(_winapi.WaitForSingleObject(handle, 15000),
                                     _winapi.WAIT_OBJECT_0, "Engine did not exit after close")
                    break
            finally:
                _winapi.CloseHandle(handle)
            time.sleep(0.1)
        while any(r["session_id"] == sid for r in sessions()):
            self.assertLess(time.monotonic(), deadline, "Session remained open after close")
            time.sleep(0.1)

    def test_portable_copy_opens_under_its_outer_identity(self):
        original = package_fixture(self.root / "original.veltopack", SOURCE.encode())
        pack = self.root / "copy.veltopack"
        with session(original) as (_, cli, mcp):
            revision = cli("get")["revision"]
            fields = dict(path=str(pack), revision=revision, media_mode="copy")
            first = mcp("pack_project", **fields)
            self.assertFalse(first["created"])
            self.assertFalse(pack.exists())
            made = cli("pack_project", **fields, preview_id=first["preview_id"])
            self.assertTrue(made["created"])
        before = pack.read_bytes()
        row = self.open_project(pack, create=False)
        sid = row["session_id"]
        with client("session") as cli:
            bound, _ = self.bind(cli, row)
            self.assertEqual(bound["project"], row["project"])
            self.assertEqual(cli("get", session_id=sid)["document"]["project"]["id"],
                             made["project_id"])
            self.assertNotIn("settings_file", cli("get", session_id=sid))
        nested = working_source(pack).with_name("side.veltopack")
        refused = manage("open_session", project=str(nested), create=True, desktop=False,
                         settings=str(self.settings))
        self.assertFalse(refused["ok"])
        self.assertFalse(nested.exists())
        self.assertEqual(before, pack.read_bytes())

    def bind(self, call, row, *, credential=None, role="viewer"):
        sid = row["session_id"]
        call("get", session_id=sid, error="session_mismatch")
        fields = {} if credential is None else {"credential": credential}
        actor = call("bind_session", session_id=sid, actor=ACTOR, **fields)
        issued = take_credential(actor) if credential is None else None
        self.assertFalse("credential" in actor)
        for field in ("actor_id", "client_id"):
            self.assertTrue(isinstance(actor[field], str) and actor[field].strip())
        self.assertEqual((actor["actor"], actor["session_id"], actor["project"], actor["role"]),
                         (ACTOR, sid, row["project"], role))
        self.assertFalse(actor["following"])
        self.assertNotIn("following_client_id", actor)
        if role == "viewer":
            self.assertEqual((actor["tracks"], actor["capabilities"]), ([], []))
        call("get", error="bad_request")
        snapshot = call("get", session_id=sid)
        self.assertEqual(local_path(snapshot["document"]["file"]), local_path(row["project"]))
        self.assertNotIn("settings_file", snapshot)
        self.assertNotIn("settings", snapshot)
        self.assertIsNone(snapshot["document"]["error"])
        self.assertIsNone(snapshot["status"]["track"])
        self.assertEqual(call("status", session_id=sid)["engine_pid"], row["pid"])
        return actor, issued

    def participants(self, call, sid, *actors):
        deadline = time.monotonic() + 5
        while True:
            result = call("list_participants", session_id=sid)
            self.assertEqual(result["session_id"], sid)
            self.assertEqual(result["project"], actors[0]["project"])
            self.assertEqual(result["client_id"], actors[0]["client_id"])
            self.assertFalse(any("credential" in row for row in result["participants"]))
            if len(result["participants"]) == len(actors) or time.monotonic() >= deadline:
                self.assertCountEqual(result["participants"], actors)
                return
            time.sleep(0.05)

    def reader(self, call, actor, revision, other):
        sid = actor["session_id"]
        for role in ("contributor", "editor"):
            call("set_participant", session_id=sid, actor_id=actor["actor_id"], role=role,
                 tracks=["lead"], error="denied")
        call("open_project", session_id=sid, revision=revision, path=str(other), error="forbidden")
        edit = dict(track="lead", mute=True)
        call("set_track", session_id=sid, revision=revision, error="denied", **edit)
        edits = [dict(op="set_track", **edit)]
        call("transaction", session_id=sid, revision=revision, edits=edits, error="denied")
        call("propose_transaction", session_id=sid, revision=revision, edits=edits,
             title="Mute lead", error="denied")

    def selection(self, call, sid, revision, track, clip):
        ctx = call("get_context", session_id=sid, fields=["selection", "ui"])
        self.assertEqual(ctx["revision"], revision)
        self.assertIsNone(ctx["ui"])
        sync = call("sync", session_id=sid, since=revision)
        self.assertIsNone(sync["document"])
        for selection in (ctx["selection"], sync["status"]):
            self.assertEqual((selection["track"], selection["clip"]), (track, clip))

    def test_headless_owner_is_exclusive_and_grants_follow_identity(self):
        path = self.root / "Owned.veltopack"
        row = self.open_project(path, create=True, claim_owner=True)
        secret = take_credential(row)
        sid = row["session_id"]
        original = path.read_bytes()
        self.assertIn("project.velto", package_members(path))
        collision = manage("open_session", project=str(path), create=True, claim_owner=True,
                           desktop=False, settings=str(self.settings))
        check_reply("open_session", collision, "already_exists")
        self.assertFalse(any("credential" in listing for listing in sessions()))
        with client("session") as cli:
            owner, _ = self.bind(cli, row, credential=secret, role="owner")
            self.assertTrue({"manage", "edit"} <= set(owner["capabilities"]))
            with client("mcp") as mcp:
                guest, key = self.bind(mcp, row)
                self.assertNotEqual(owner["actor_id"], guest["actor_id"])
                grant = dict(session_id=sid, actor_id=guest["actor_id"], role="contributor",
                             tracks=["keys"])
                restricted = dict(guest, role="contributor", tracks=["keys"])
                cli("set_participant", **grant)
                defaults = dict(restricted, capabilities=["edit", "propose", "undo"])
                self.participants(mcp, sid, defaults, owner)
                cli("set_participant", **grant, capabilities=[])
                self.participants(mcp, sid, restricted, owner)
                revision = cli("get", session_id=sid)["revision"]
                edit = dict(session_id=sid, revision=revision, track="keys", mute=True)
                mcp("set_track", **edit, error="denied")
                cli("set_participant", **grant, capabilities=["propose"])
                self.participants(mcp, sid, dict(restricted, capabilities=["propose"]), owner)
                mcp("set_track", **edit, error="denied")
                mcp("preview_transaction", session_id=sid, revision=revision,
                    edits=[dict(op="set_track", track="keys", mute=True)])
            self.participants(cli, sid, owner)
            with client("mcp") as resumed:
                current, _ = self.bind(resumed, row, credential=key, role="contributor")
                self.assertEqual(current["actor_id"], guest["actor_id"])
                self.assertNotEqual(current["client_id"], guest["client_id"])
                self.assertEqual((current["tracks"], current["capabilities"]), (["keys"], ["propose"]))
                cli("set_participant", session_id=sid, actor_id=guest["actor_id"], role="viewer")
                self.participants(resumed, sid, dict(guest, client_id=current["client_id"]), owner)
        self.assertEqual(path.read_bytes(), original)

    def test_managed_sessions(self):
        blank = self.root / "Project.veltopack"
        score = self.root / "Second" / blank.name
        score.parent.mkdir()
        package_fixture(score, SOURCE.encode())
        score_bytes = score.read_bytes()
        first = self.open_project(blank, create=True)
        original = blank.read_bytes()
        second = self.open_project(score, create=False)
        for field in ("session_id", "pid", "port"):
            self.assertNotEqual(first[field], second[field])
        sid = second["session_id"]
        other = first["session_id"]

        with client("session") as cli:
            with client("mcp") as mcp:
                reused = mcp("open_session", project=str(blank), desktop=False)
                self.assertTrue(reused["reused"])
                self.assertFalse("credential" in reused)
                for grant in (dict(settings=str(self.settings)), dict(media_dirs=[str(self.root)]),
                              dict(media_dirs=[])):
                    mcp("open_session", project=str(blank), desktop=False, error="forbidden", **grant)
                mcp("open_session", project=str(self.root / "unauthorized.veltopack"),
                    desktop=False, create=True, claim_owner=True, error="forbidden")
                self.assertFalse((self.root / "unauthorized.veltopack").exists())
                # Backup work can change idle/active between requests.
                def identity(row):
                    return tuple(row[k] for k in ("session_id", "port", "pid", "project", "build"))
                self.assertEqual(identity(reused), identity(first))
                listed = cli("list_sessions")["sessions"]
                owned = [r for r in listed if local_path(r["project"]) in (blank, score)]
                self.assertCountEqual([identity(r) for r in owned], [identity(first), identity(second)])

                reviewer, _ = self.bind(cli, second)
                peer, credential = self.bind(mcp, second)
                self.assertNotEqual(reviewer["actor_id"], peer["actor_id"])
                self.assertNotEqual(reviewer["client_id"], peer["client_id"])
                self.participants(cli, sid, reviewer, peer)
                self.participants(mcp, sid, peer, reviewer)
                mcp("close_session", session_id=sid, error="busy")
                cli("bind_session", session_id=sid, actor=ACTOR, error="conflict")
                snapshot = cli("get", session_id=sid)["document"]
                revision = snapshot["revision"]
                self.assertEqual(snapshot["source"], SOURCE)
                self.reader(cli, reviewer, revision, blank)
                self.reader(mcp, peer, revision, blank)

                cli("select", session_id=sid, track="bass", clip="b")
                mcp("select", session_id=sid, track="lead", clip="a")
                self.selection(cli, sid, revision, "bass", "b")
                self.selection(mcp, sid, revision, "lead", "a")
                with client("session") as sibling:
                    twin, _ = self.bind(sibling, second, credential=credential)
                    self.assertEqual(twin["actor_id"], peer["actor_id"])
                    self.assertNotEqual(twin["client_id"], peer["client_id"])
                    self.participants(sibling, sid, twin, reviewer, peer)
                    sibling("follow_selection", session_id=sid, follow=True, client_id=peer["client_id"])
                    self.selection(sibling, sid, revision, "lead", "a")
                self.participants(cli, sid, reviewer, peer)
                target = reviewer["client_id"]
                mcp("follow_selection", session_id=sid, follow=True, client_id=target)
                following = dict(peer, following=True, following_client_id=target)
                self.participants(cli, sid, reviewer, following)
                self.selection(mcp, sid, revision, "bass", "b")
                cli("select", session_id=sid, track="keys")
                self.selection(mcp, sid, revision, "keys", None)
                cli("select", session_id=sid, track="bass", clip="b")
                self.selection(cli, sid, revision, "bass", "b")

                # A second binding in one process must not redirect the first socket.
                guest, _ = self.bind(mcp, first)
                self.participants(mcp, other, guest)
                self.participants(mcp, sid, following, reviewer)
                self.selection(mcp, sid, revision, "bass", "b")
                self.assertEqual(mcp("unbind_session", session_id=other),
                                 {"session_id": other, "unbound": True})
                mcp("get", session_id=other, error="session_mismatch")
                mcp("follow_selection", session_id=sid, follow=False)
                self.selection(mcp, sid, revision, "lead", "a")
                cli("get", session_id=other, error="session_mismatch")
                mcp("follow_selection", session_id=sid, follow=True, client_id=target)

            self.participants(cli, sid, reviewer)
            self.selection(cli, sid, revision, "bass", "b")
            with client("mcp") as reconnect:
                fresh, _ = self.bind(reconnect, second, credential=credential)
                self.assertEqual(fresh["actor_id"], peer["actor_id"])
                self.assertNotIn(fresh["client_id"], (reviewer["client_id"], peer["client_id"]))
                self.participants(cli, sid, reviewer, fresh)
                self.selection(reconnect, sid, revision, None, None)
                self.reader(reconnect, fresh, revision, blank)
                self.assertEqual(reconnect("get", session_id=sid)["document"], snapshot)
        self.assertEqual(blank.read_bytes(), original)
        self.assertEqual(score.read_bytes(), score_bytes)


if __name__ == "__main__":
    unittest.main()
