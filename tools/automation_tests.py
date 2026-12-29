"""Exercise trusted actions with a temporary manifest, project and settings."""

import hashlib
import json
from pathlib import Path
import time
from event_tests import add_fixtures


EXAMPLES = Path(__file__).resolve().parents[1] / "examples" / "actions"
EXAMPLE = "user.humanize_notes"
PROBE = """def run(ctx, mode="deny"):
    import time
    if mode == "deny":
        assert "selection" not in ctx and "project" not in ctx and "graph" not in ctx
        assert "transport" not in ctx and "ui" not in ctx
    if mode == "view":
        ctx.ui.show_panel("mixer")
        ctx.actions.seek(1.25)
        return {"id": ctx.trigger.id}
    with ctx.transaction("Probe") as tx:
        tx.set_track("keys", mute=True)
        if mode == "invalid":
            tx.set_track("missing", mute=True)
    if mode == "fail":
        raise RuntimeError("deliberate worker failure")
    if mode == "stale":
        time.sleep(1)
    if mode == "sleep":
        time.sleep(30)
"""


def prepare_manifest(directory):
    manifest = directory / "trusted.json"
    catalog = json.loads((EXAMPLES / "trusted.json").read_bytes())
    add_fixtures(directory, catalog)
    action = catalog["actions"][0]
    script = (EXAMPLES / action["path"]).read_bytes()
    assert hashlib.sha256(script).hexdigest() == action["sha256"]
    (directory / action["path"]).write_bytes(script)
    (directory / "probe.py").write_bytes(PROBE.encode())
    for name, permissions, timeout in [
        ("probe", ["project.write", "ui.write", "transport.write"], 5000),
        ("denied", [], 5000),
        ("timeout", ["project.write"], 150),
    ]:
        catalog["actions"].append({
            "id": "user." + name, "name": name, "description": "Test worker",
            "path": "probe.py", "sha256": hashlib.sha256(PROBE.encode()).hexdigest(),
            "permissions": permissions, "timeout_ms": timeout,
            "inputSchema": {"type": "object", "properties": {"mode": {"type": "string"}}},
        })
    catalog["actions"].append({
        "id": "user.macro", "name": "Macro", "description": "Test a two-edit macro",
        "permissions": ["project.write"],
        "edits": [{"op": "set_tempo", "tempo": 120},
                  {"op": "set_track", "track": "keys", "gain": -5}],
    })
    manifest.write_bytes(json.dumps(catalog).encode())
    return manifest


def verify_automation(path, cli, mcp, rpc, *, actions_dir, include_transport=True):
    def poll(read, ready, timeout=10):
        deadline = time.monotonic() + timeout
        while True:
            value = read()
            if ready(value):
                return value
            assert time.monotonic() < deadline, value
            time.sleep(0.05)

    def finish(start, state="completed", via=cli):
        assert start["state"] == "running", start
        job = start["job"]
        task = poll(lambda: via("get_actions_status", job=job)["tasks"][0],
                    lambda t: t["state"] != "running")
        assert (task["job"], task["state"]) == (job, state), task
        return task

    def probe(mode, action="probe"):
        return cli("execute_action", id="user." + action, arguments={"mode": mode})

    def undo():
        cli("undo", revision=cli("source")["revision"])

    original = path.read_bytes()
    assert EXAMPLE in {t["name"] for t in rpc("tools/list")["tools"]}
    assert "user.probe" not in {t["name"] for t in rpc("tools/list")["tools"]}
    assert mcp("user.probe", success=False)["code"] == "denied"
    assert mcp("describe_action", id="user.probe", success=False)["code"] == "denied"
    assert cli("describe_action", id=EXAMPLE)["shortcut"] == "Ctrl+Alt+H"
    assert mcp("execute_action", id=EXAMPLE, selection={"note_ids": []},
               success=False)["code"] == "unavailable"
    assert cli("execute_action", id=EXAMPLE, arguments={"amount": 0},
               success=False)["code"] == "invalid"

    # The same action runs by ID with an explicit selection and as a dynamic
    # MCP tool using a published desktop selection. A sibling note stays intact.
    cli("edit_note", revision=cli("source")["revision"], action="add",
        track="keys", clip="a", start=2, midi=65, velocity=105)
    base = path.read_bytes()
    sub = mcp("subscribe_events", topics=["selection", "action", "project"])["subscription"]
    for index in (0, 1):
        page = cli("query", entity="notes", fields=["id", "track", "clip", "velocity"])
        assert page["total"] == 2 and page["offset"] == 0
        notes = page["items"]
        revision = page["revision"]
        selected = dict(track="keys", clip="a", note_ids=[notes[index]["id"]])
        args = dict(amount=5, seed=42)
        if index == 0:
            start = cli("execute_action", id=EXAMPLE, arguments=args,
                        revision=revision, selection=selected)
            assert mcp("get_actions_status", job=start["job"], success=False)["code"] == "denied"
            result = finish(start)
        else:
            view = dict(selected, window="fixture", panel="piano", windowFocus=True,
                        revision=revision, pianoRollFocus=True)
            cli("sync", view={**view, "note_ids": []})
            cli("sync", view=view)
            ctx = mcp("get_context", fields=["selection", "ui"])
            assert ctx["selection"]["notes"][0]["id"] == notes[index]["id"]
            assert ctx["ui"]["window"] == "fixture"
            result = finish(mcp(EXAMPLE, **args), via=mcp)
        assert result["result"] == {"changed": 1, **args} and result["logs"], result
        after = mcp("query", entity="notes", fields=["id", "track", "clip", "velocity"])
        assert after["revision"] == revision + 1
        assert 1 <= abs(after["items"][index]["velocity"] - notes[index]["velocity"]) <= 5
        assert after["items"][1 - index] == notes[1 - index]
        assert cli("execute_action", id=EXAMPLE, selection=selected, revision=revision,
                   success=False)["code"] == "conflict"
        undo()
        assert path.read_bytes() == base
    changes = mcp("get_changes", subscription=sub)
    assert not changes["truncated"]
    assert {e["topic"] for e in changes["events"]} == {"selection", "action", "project"}
    assert mcp("get_changes", subscription=sub)["events"] == []
    mcp("unsubscribe_events", subscription=sub)
    undo()
    assert path.read_bytes() == original

    # No unsuccessful job may leak staged edits or create an undo entry.
    before = cli("source")
    assert finish(probe("deny", "denied"), "failed")["code"] == "denied"
    assert "deliberate worker failure" in finish(probe("fail"), "failed")["error"]
    assert finish(probe("invalid"), "failed")["code"] == "invalid"
    assert "timed out" in finish(probe("sleep", "timeout"), "failed")["error"]
    sleepy = probe("sleep")
    assert cli("cancel_action", job=sleepy["job"])["state"] == "cancelled"
    finish(sleepy, "cancelled")
    assert cli("source") == before and path.read_bytes() == original

    pending = probe("stale")
    mcp("set_tempo", revision=before["revision"], tempo=112)
    assert finish(pending, "failed")["code"] == "conflict"
    assert not cli("get")["document"]["project"]["tracks"][0]["mute"]
    undo()
    cli("execute_action", id="user.macro")
    project = mcp("get")["document"]["project"]
    assert project["tempo"] == 120 and project["tracks"][0]["gain_db"] == -5
    undo()
    if include_transport:
        cursor = cli("get_changes", limit=1)["latest"]
        cli("sync", view=dict(view, revision=cli("source")["revision"]))
        result = finish(probe("view"))
        assert result["result"] == {"id": "user.probe"}
        assert cli("status")["status"]["beat"] == 1.25
        assert cli("get_changes", since=cursor, topics=["ui"])["events"][-1]["data"]["id"] == "ui.show_panel"
        cli("stop")

    # Revoke approval while a worker is running. Restore only the supplied
    # example for the later GUI checks and leave the repository untouched.
    sleeping = probe("sleep")
    (actions_dir / "probe.py").write_bytes((PROBE + "\n# Changed after approval.\n").encode())
    revoked = poll(lambda: cli("list_actions"), lambda catalog: bool(catalog["error"]))
    assert not any(a["id"].startswith("user.") for a in revoked["actions"])
    assert "approval" in finish(sleeping, "failed")["error"].lower()
    (actions_dir / "trusted.json").write_bytes((EXAMPLES / "trusted.json").read_bytes())
    poll(lambda: cli("list_actions"), lambda catalog: not catalog["error"])
    assert mcp("describe_action", id=EXAMPLE)["id"] == EXAMPLE
    assert path.read_bytes() == original
    cli("select", track="keys", clip="a")
    assert cli("get_settings")["settings"]["language"] == "en"
    print("PASS: trusted CLI/MCP actions, snapshots, permissions, failures, cancellation and revocation")
