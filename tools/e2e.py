"""Run after cargo build --workspace. Pass --gui to test egui controls in memory."""
import argparse
import json
import os
from pathlib import Path
import queue
import socket
import subprocess
import tempfile
import threading
import time

from automation_tests import prepare_manifest, verify_automation
from event_tests import verify_events
from isolated_session import (BIN, EXE, package_fixture, package_members, run_case, session,
                              test_programs, working_source)
from transaction_tests import verify_curve_routing, verify_transactions


SOURCE = """velto 1
title "Studio // E2E"
tempo 110
meter 4/4
bars 2
track keys "Piano"
  clip a 1:1 one
end
pattern one 1
  note 1:1 60 1
end
finish
"""


def verify(package, server, args, bridge, options):
    path = working_source(package)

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
    assert package.samefile(initial["file"])
    assert initial["project"]["tempo"] == 110
    rpc("initialize", protocolVersion="2025-11-25", capabilities={},
        clientInfo={"name": "velto-test", "version": "1"})
    rpc("notifications/initialized")
    if options.events_only:
        verify_events(path, cli, mcp, wait_for)
        return
    manifest = cli("describe")
    assert manifest["tools"] + manifest["extensions"] == rpc("tools/list")["tools"]
    config = package.with_name("settings.json")
    assert json.loads(config.read_text("utf-8")) == {"language": "en"}
    assert cli("get_settings") == mcp("get_settings")
    assert not cli("get_settings")["settings_error"]
    assert "language" in str(manifest["tools"])
    assert mcp("set_settings", language="zh")["settings"]["language"] == "zh"
    assert json.loads(config.read_text("utf-8")) == {"language": "zh"}
    localized = cli("describe")
    assert localized["tools"] + localized["extensions"] == rpc("tools/list")["tools"]
    assert localized == manifest
    assert mcp("validate", success=False, source="bad")["error"].isascii()
    snapshot = cli("get")
    assert snapshot["settings"]["language"] == "zh"
    assert cli("sync", since=initial["revision"]) == {**snapshot, "document": None}
    assert mcp("sync") == snapshot
    for catalog in (manifest, localized):
        get = next(tool for tool in catalog["tools"] if tool["name"] == "get")
        for field in snapshot:
            assert field in get["description"], (field, get["description"])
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
    if options.no_audio:
        # This path deliberately excludes transport, audio scheduling and rendering.
        cli("select", track="keys", clip="a")
        verify_midi_controls(cli, mcp)
        verify_automation(path, cli, mcp, rpc, actions_dir=package.parent, include_transport=False)
        verify_transactions(path, cli, mcp)
        verify_curve_routing(path, cli, mcp)
        assert path.read_bytes() == SOURCE.encode()
        if options.gui:
            cli("select", track="keys", clip="a")
            verify_gui(args[-1], no_audio=True)
            assert mcp("get_settings")["settings"]["language"] == "zh"
            assert path.read_bytes() == SOURCE.encode()
        print("PASS: non-audio settings, commands, actions, transactions and undo")
        return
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
    for params in ({}, {"track": "keys"}):
        silenced = cli("stop_sounds", **params)
        assert silenced == mcp("stop_sounds", **params) == mcp("velto.stop_sounds", **params)
        assert silenced["revision"] == now["revision"] and silenced["status"]["beat"] == 2.5
    for params in ({"track": "missing"}, {"track": None}, {"revision": now["revision"]}):
        assert cli("stop_sounds", success=False, **params) == mcp("stop_sounds", success=False, **params)
    assert cli("source") == now
    assert mcp("stop") == cli("stop")
    assert cli("status")["status"]["beat"] == 0
    # Exercise play through both transports without starting a physical device.
    for op in (tool["name"] for tool in manifest["tools"]):
        extra = {"unexpected_arg": True}
        assert cli(op, success=False, **extra) == mcp(op, success=False, **extra)
    verify_events(path, cli, mcp, wait_for)
    verify_automation(path, cli, mcp, rpc, actions_dir=package.parent)
    assert cli("source")["source"] == now["source"]
    if options.gui:
        # Render the actual egui views without a physical display, then click the controls.
        verify_gui(args[-1], no_audio=False)
        assert mcp("get_settings")["settings"]["language"] == "zh"
        assert mcp("status")["status"]["beat"] == 1.5
        assert cli("source")["source"] == now["source"]
        assert cli("get")["document"]["project"]["tempo"] == 110
    verify_transactions(path, cli, mcp)
    backup = package.with_name("backup.veltopack")
    request = dict(path=str(backup), revision=cli("source")["revision"], media_mode="copy")
    plan = cli("pack_project", **request)
    assert not plan["created"] and not backup.exists()
    made = mcp("pack_project", **request, preview_id=plan["preview_id"])
    assert made["created"] and backup.samefile(made["project"])
    copy = package_members(backup)["project.velto"]
    copy_id = made["project_id"].encode()
    assert copy == path.read_bytes().replace(b"velto 1", b"velto 1 id " + copy_id, 1)
    mcp("pack_project", **request, success=False)
    assert package_members(backup)["project.velto"] == copy
    blank = SOURCE.replace("clip a ", "clip first ").replace("  note 1:1 60 1\n", "")
    graph = package_fixture(package.with_name("graph.veltopack"), blank.encode())
    with session(graph) as (_, graph_cli, graph_mcp):
        verify_graph(graph.parent, graph_cli, graph_mcp)
    with session(backup) as (_, reader, peer):
        reopened = peer("get")["document"]
        assert reopened["source"].encode() == copy
        assert reopened["project"]["id"].encode() == copy_id
        peer("set_settings", desktop={"grid": 0.5})
        assert reader("get_settings")["settings"]["desktop"]["grid"] == 0.5
    print(f"PASS: {len(manifest['tools'])} CLI/MCP tools, hot reload, recovery, edits, conflicts, history, transport")


def verify_graph(directory, cli, mcp):
    def revision():
        return cli("source")["revision"]

    empty = cli("get")["document"]
    assert not empty["error"] and not empty["project"]["tracks"][0]["clips"][0]["notes"]
    mcp("edit_track", revision=revision(), action="add", name="Bus")
    bus = cli("status")["status"]["track"]
    cli("edit_track", revision=revision(), action="update", track="keys", output=bus)
    before = cli("source")
    mcp("edit_track", success=False, revision=before["revision"], action="update", track=bus, output="keys")
    assert cli("source") == before
    cli("edit_note", revision=revision(), action="add", track="keys", clip="first", start=0.2, midi=60)
    mcp("edit_note", revision=revision(), action="quantize", track="keys", clip="first", grid=0.25)
    mcp("edit_clip", revision=revision(), action="duplicate", track="keys", clip="first", start=4)
    keys = next(t for t in cli("get")["document"]["project"]["tracks"] if t["id"] == "keys")
    assert keys["output"] == bus and len(keys["clips"]) == 2
    assert keys["clips"][0]["notes"][0]["start"] == 0.25
    cli("set_transport", master_gain=-3, metronome=True, loop_start=1, loop_end=3)
    assert mcp("status")["status"]["loop_end"] == 3
    wav = directory / "mix.wav"
    cli("export_wav", path=str(wav))
    until = time.monotonic() + 15
    while True:
        job = mcp("status")["status"]["export"]
        if job["done"]:
            assert not job["error"], job
            break
        assert time.monotonic() < until, job
        time.sleep(0.05)
    import wave
    with wave.open(str(wav), "rb") as audio:
        assert audio.getnchannels() == 2 and audio.getframerate() == 48000
        assert any(audio.readframes(48000))
    midi = directory / "notes.mid"
    mcp("export_midi", path=str(midi))
    assert midi.read_bytes().startswith(b"MThd")
    cli("import_midi", revision=revision(), path=str(midi))
    assert mcp("get")["document"]["project"]["tracks"][0]["clips"][0]["notes"]


def verify_midi_controls(cli, mcp):
    """Only controllers and release messages. No note requests or audio device."""
    key = dict(source="keyboard", window="main", trigger_id="pedal")
    route = dict(**key, targets=["selected_track"], channel=1)
    assert cli("midi.cc", controller=11, value=100, **route)["targets"] == ["keys"]
    assert not mcp("midi.sustain", **route)["repeated"]
    assert mcp("midi_input", action="sustain", **route)["repeated"]
    assert cli("midi.note_off", **key)["released"] == 0
    assert mcp("execute_action", id="midi.note_off", arguments=key)["released"] == 1
    assert mcp("midi_input", action="note_off", **key)["released"] == 0


def saved_desktops():
    """Reopen the same local preferences twice, without granting any extension access."""
    with tempfile.TemporaryDirectory() as temp:
        project = package_fixture(Path(temp) / "bindings.veltopack", SOURCE.encode())
        custom = {
            "keys": [
                {"key": "f10 f11", "command": "velto.mixer", "when": "notesSelected"},
                {"key": "f12", "command": "layer.hold", "trigger": "hold",
                 "args": {"layer": "custom"}},
            ],
            "layers": [{"id": "custom", "bindings": []}],
            "theme": {"zoom_percent": 125},
        }
        cleared = {**custom, "keys": [], "layers": []}
        with session(project) as (_, cli, _):
            cli("set_settings", desktop=custom)
        with session(project) as (_, cli, mcp):
            saved = mcp("get_settings")["settings"]["desktop"]
            assert saved == custom
            mcp("set_settings", desktop=cleared)
            assert not cli("status")["status"]["can_undo"]
        with session(project) as (_, cli, _):
            empty = cli("get_settings")["settings"]["desktop"]
            assert empty == cleared
        assert package_members(project)["project.velto"] == SOURCE.encode()
        return json.dumps([saved, empty])


def verify_keyboard():
    """Replay egui's real messages on a loopback socket with an input-only session."""
    run_case("velto-ui", "keyboard::tests::customization::reopened_desktops_match_effective_shortcuts",
             "--ignored", env={**os.environ, "VELTO_SAVED_BINDINGS": saved_desktops()})
    for name, variable in (("keyboard_layer_trace", "VELTO_KEYBOARD_TRACE"),
                           ("keyboard_control_trace", "VELTO_CONTROL_TRACE")):
        output = run_case("velto-ui", f"keyboard::tests::{name}")
        prefix = f"{variable}="
        trace, = (line.split(prefix, 1)[1] for line in output.splitlines() if prefix in line)
        run_case("velto-engine", f"session::midi_input::connections::replay_{name}",
                 "--ignored", env={**os.environ, variable: trace})
    print("PASS: keyboard layers, live controls, track switches, releases and disconnect")


def verify_gui(port, *, no_audio):
    if no_audio:
        verify_keyboard()
    env = dict(os.environ, VELTO_TEST_PORT=port, VELTO_TEST_NO_AUDIO=str(int(no_audio)))
    run_case("velto-ui", "editor::live_tests::live_gui_parity", "--ignored", env=env)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--gui", action="store_true", help="Exercise egui controls in memory.")
    parser.add_argument("--no-audio", action="store_true",
                        help="Run only settings, editing, scripting and optional GUI checks.")
    parser.add_argument("--events-only", action="store_true",
                        help="Exercise event subscriptions against a temporary engine.")
    options = parser.parse_args()
    if options.gui and not options.events_only:
        test_programs()
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = ["--port", str(probe.getsockname()[1])]
    with tempfile.TemporaryDirectory() as temp:
        path = package_fixture(Path(temp).resolve() / "test.veltopack", SOURCE.encode())
        args = [BIN / ("velto-cli" + EXE), *port]
        actions = prepare_manifest(path.parent)
        with subprocess.Popen([BIN / ("velto-engine" + EXE), path, *port,
                               "--settings", path.with_name("settings.json"),
                               "--actions", actions], cwd=temp) as server:
            try:
                with subprocess.Popen([*args, "mcp"], cwd=temp, stdin=subprocess.PIPE,
                                      stdout=subprocess.PIPE, encoding="utf-8") as bridge:
                    try:
                        verify(path, server, args, bridge, options)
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
