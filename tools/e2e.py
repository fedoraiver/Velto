"""Run after cargo build --workspace. Pass --gui to test egui controls in memory."""
import json
import os
from pathlib import Path
import queue
import socket
import subprocess
import sys
import tempfile
import threading
import time


ROOT = Path(__file__).resolve().parents[1]
BIN = ROOT / "target" / "debug"
EXE = ".exe" if os.name == "nt" else ""
SOURCE = """velto 1
title "验收 // E2E"
tempo 110
meter 4/4
bars 2
track keys "钢琴"
  clip a 1:1 one
end
pattern one 1
  note 1:1 60 1
end
finish
"""


def verify(path, server, args, bridge):
    def cli(op, *, success=True, starting=False, **params):
        # Exercise defaults, an argv object, and JSON via stdin.
        stdin = json.dumps(params) if "source" in params else None
        tail = ["-"] if stdin else [json.dumps(params)] if params else []
        call = subprocess.run([*args, op, *tail], input=stdin, capture_output=True,
                              encoding="utf-8", timeout=12)
        assert call.stdout, (op, call.returncode, call.stderr)
        msg = json.loads(call.stdout)
        if starting and msg.get("code") == "transport":
            return {}
        assert msg["ok"] == success == (call.returncode == 0), (op, msg)
        return msg["result"] if success else msg

    def wait_for(source, valid=True):
        until = time.monotonic() + 12
        last = None
        while time.monotonic() < until:
            assert server.poll() is None, f"engine exited: {server.returncode}"
            last = cli("get", starting=source == SOURCE).get("document")
            if last and last["source"] == source and (not last["error"]) == valid:
                return last
            time.sleep(0.08)
        raise AssertionError(f"Timed out waiting for engine: {last!r}")

    replies = queue.Queue()

    def read_lines():
        for line in bridge.stdout:
            replies.put(line)
        replies.put(None)

    threading.Thread(target=read_lines, daemon=True).start()

    def rpc(method, **params):
        req = {"jsonrpc": "2.0", "method": method, "params": params}
        if not method.startswith("notifications/"):
            req["id"] = method
        print(json.dumps(req), file=bridge.stdin, flush=True)
        if "id" in req:
            line = replies.get(timeout=12)
            assert line, f"MCP closed while handling {method}"
            response = json.loads(line)
            assert response.get("id") == method and "result" in response, response
            return response["result"]

    def mcp(op, *, success=True, **params):
        result = rpc("tools/call", name=op, arguments=params)
        msg = json.loads(result["content"][0]["text"])
        assert msg["ok"] == success == (not result["isError"]), (op, msg)
        return msg["result"] if success else msg

    initial = wait_for(SOURCE)
    assert initial["project"]["tempo"] == 110
    rpc("initialize", protocolVersion="2025-11-25", capabilities={},
        clientInfo={"name": "velto-test", "version": "1"})
    rpc("notifications/initialized")
    manifest = cli("describe")
    assert manifest["tools"] == rpc("tools/list")["tools"]
    config = path.with_name("settings.json")
    assert json.loads(config.read_text("utf-8")) == {"language": "en"}
    assert cli("get_settings") == mcp("get_settings")
    assert not cli("get_settings")["settings_error"]
    assert "language" in str(manifest["tools"])
    assert mcp("set_settings", language="zh")["settings"]["language"] == "zh"
    assert json.loads(config.read_text("utf-8")) == {"language": "zh"}
    localized = cli("describe")
    assert localized["tools"] == rpc("tools/list")["tools"]
    assert localized != manifest
    assert cli("describe", lang="en") == manifest
    for zh, en in zip(localized["tools"], manifest["tools"], strict=True):
        assert zh["name"] == en["name"] and zh["inputSchema"] == en["inputSchema"]
        assert zh["description"] != en["description"]
    assert "第" in mcp("validate", success=False, source="bad")["error"]
    snapshot = cli("get")
    assert snapshot["settings"]["language"] == "zh"
    assert cli("sync", since=initial["revision"]) == {**snapshot, "document": None}
    assert mcp("sync") == snapshot
    for catalog in (manifest, localized):
        sync = next(tool for tool in catalog["tools"] if tool["name"] == "sync")
        for field in (*snapshot, "since", "null"):
            assert field in sync["description"], (field, sync["description"])
    assert cli("set_settings", success=False, language="fr")["code"] == "bad_request"

    def wait_config(language, invalid):
        until = time.monotonic() + 6
        while time.monotonic() < until:
            result = mcp("get_settings")
            if result["settings"]["language"] == language and bool(result["settings_error"]) == invalid:
                return
            time.sleep(0.05)
        raise AssertionError(result)

    config.write_text('{"language":', "utf-8")
    wait_config("zh", True)
    assert cli("set_settings", success=False, language="en")["code"] == "settings"
    assert config.read_text("utf-8") == '{"language":'
    config.write_text('{"language":"en","future":42}', "utf-8")
    wait_config("en", False)
    cli("set_settings", language="zh")
    cli("set_settings", language="en")
    assert json.loads(config.read_text("utf-8")) == {"language":"en","future":42}
    assert cli("get")["document"] == initial and not cli("status")["status"]["can_undo"]
    assert mcp("get") == cli("get")
    assert cli("validate", source=SOURCE) == mcp("validate", source=SOURCE)
    rev = initial["revision"]
    for op, params in [
        ("set_track", {"revision": rev, "track": "missing", "gain": -6}),
        ("set_track", {"revision": rev, "track": "keys", "gain": 13}),
        ("seek", {"beat": 900}),
        ("validate", {"source": SOURCE.replace("finish", "")}),
        ("replace", {"revision": rev, "from": "1", "to": "0"}),
        ("set_tempo", {"revision": rev, "tempo": 119, "unknown": True}),
    ]:
        assert cli(op, success=False, **params) == mcp(op, success=False, **params)
    assert cli("get")["document"] == initial

    # Same-sized edit, invalid document retaining the last good model, then atomic save.
    changed = SOURCE.replace("110", "121")
    path.write_bytes(changed.encode())
    assert mcp("set_tempo", success=False, revision=rev, tempo=118)["code"] == "conflict"
    assert path.read_bytes().decode() == changed
    good = wait_for(changed)
    assert good["project"]["tempo"] == 121 and good["revision"] > initial["revision"]
    broken = changed.replace("tempo 121", "tempo NaN")
    path.write_bytes(broken.encode())
    bad = wait_for(broken, False)
    assert bad["project"] == good["project"]
    assert mcp("source")["error"] == bad["error"]
    tmp = path.with_suffix(".tmp")
    tmp.write_bytes(changed.encode())
    tmp.replace(path)
    restored = wait_for(changed)
    assert restored["project"] == good["project"]

    old = restored["revision"]
    cli("set_tempo", revision=old, tempo=133)
    after_tempo = mcp("get")["document"]
    assert after_tempo["project"]["tempo"] == 133 and after_tempo["revision"] > old
    assert path.read_bytes().decode() == after_tempo["source"]
    stale = {"revision": old, "source": SOURCE}
    denied = cli("apply", success=False, **stale)
    assert denied["code"] and denied["error"] and denied == mcp("apply", success=False, **stale)
    assert cli("get")["document"] == after_tempo
    assert path.read_bytes().decode() == after_tempo["source"]

    mcp("set_track", revision=after_tempo["revision"], track="keys", mute=True, pan=0.25)
    edited = cli("get")["document"]
    track = edited["project"]["tracks"][0]
    assert track["mute"] and track["pan"] == 0.25
    assert path.read_bytes().decode() == edited["source"]
    cli("undo", revision=edited["revision"])
    undo = mcp("source")
    assert undo["source"] == after_tempo["source"]
    mcp("redo", revision=undo["revision"])
    assert cli("source")["source"] == edited["source"]
    assert path.read_bytes().decode() == edited["source"]

    cli("select", track="keys", clip="a")
    mcp("seek", beat=2.5)
    cli("loop", enabled=True)
    status = cli("status")
    assert mcp("status") == status
    state = status["status"]
    assert (state["track"], state["clip"], state["beat"]) == ("keys", "a", 2.5)
    assert state["looping"] and not state["playing"]
    assert cli("sync", since=status["revision"])["status"] == state

    cli("apply", revision=status["revision"], source=SOURCE)
    assert mcp("sync", since=status["revision"]) == cli("get")
    assert mcp("source")["source"] == SOURCE
    assert path.read_bytes().decode() == SOURCE
    mcp("replace", revision=cli("source")["revision"], **{"from": "E2E", "to": "aaa"})
    now = cli("source")
    assert "aaa" in now["source"]
    assert mcp("replace", success=False, revision=now["revision"],
               **{"from": "aa", "to": "b"})["code"] == "invalid"
    assert cli("source") == now
    assert cli("pause") == mcp("pause")
    assert cli("status")["status"]["beat"] == 2.5
    assert mcp("stop") == cli("stop")
    assert cli("status")["status"]["beat"] == 0
    # Exercise play through both transports without starting a physical device.
    for op in (tool["name"] for tool in manifest["tools"]):
        extra = {"unexpected_arg": True}
        assert cli(op, success=False, **extra) == mcp(op, success=False, **extra)
    if "--gui" in sys.argv:
        # Render the actual egui views without a physical display, then click the controls.
        env = dict(os.environ, VELTO_TEST_PORT=args[-1])
        subprocess.run(["cargo", "test", "-p", "velto-ui", "live_gui_parity", "--",
                        "--ignored", "--nocapture"], env=env, cwd=ROOT, check=True)
        assert mcp("get_settings")["settings"]["language"] == "zh"
        assert mcp("status")["status"]["beat"] == 1.5
        assert cli("source") == now
        assert cli("get")["document"]["project"]["tempo"] == 110
    print(f"PASS: {len(manifest['tools'])} CLI/MCP tools, hot reload, recovery, edits, conflicts, history, transport")


def main():
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = ["--port", str(probe.getsockname()[1])]
    with tempfile.TemporaryDirectory() as temp:
        path = Path(temp) / "test.velto"
        path.write_bytes(SOURCE.encode())
        args = [BIN / ("velto" + EXE), *port]
        with subprocess.Popen([BIN / ("velto-engine" + EXE), path, *port,
                               "--settings", path.with_name("settings.json")], cwd=temp) as server:
            try:
                with subprocess.Popen([*args, "mcp"], cwd=temp, stdin=subprocess.PIPE,
                                      stdout=subprocess.PIPE, encoding="utf-8") as bridge:
                    try:
                        verify(path, server, args, bridge)
                    finally:
                        bridge.stdin.close()
                        try:
                            bridge.wait(timeout=3)
                        except subprocess.TimeoutExpired:
                            bridge.kill()
            finally:
                server.kill()


if __name__ == "__main__":
    main()
