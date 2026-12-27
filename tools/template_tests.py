"""Exercise project templates in isolated sessions after building velto and velto-engine."""
import hashlib
import json
import os
from contextlib import contextmanager
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
import time


ROOT = Path(__file__).resolve().parents[1]
BIN = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")).resolve() / "debug"
EXE = ".exe" if os.name == "nt" else ""
SOURCE = b"""velto 1
title "Band"
tempo 110
meter 4/4
bars 8
// Keep the custom routing.
track keys "Keys"
  sound triangle
  output bus
  gain -8
  clip a 1:1 empty
end
track bus "Group"
  gain -3
end
pattern empty 1
end
finish
""".replace(b"\n", b"\r\n")
PROBE = b"""def run(ctx, mode):
    if mode == "persist":
        ctx.actions.invoke("velto.persist_project_id")
        return ctx.project.id
    if mode == "write":
        assert "project" not in ctx
        with ctx.transaction("Persist ID") as tx:
            tx.edit("persist_project_id")
    elif mode == "new":
        assert "Script" in ctx.templates
        ctx.actions.invoke("velto.new_from_template", id="Script", path="script.velto")
    elif mode == "init":
        with ctx.transaction("Initialize") as tx:
            tx.set_track("keys", gain=-4)
    else:
        assert "templates" not in ctx
        ctx.actions.invoke("velto.save_template", id="Script")
        if mode == "cancel":
            import time
            time.sleep(3)
        if mode == "mixed":
            ctx.actions.invoke("velto.save_template", id="Another")
"""


def trust(directory):
    (directory / "probe.py").write_bytes(PROBE)
    actions = []
    for name, permissions in [
        ("denied", ["project.read"]),
        ("persist", ["project.read", "project.write"]),
        ("write", ["project.write"]),
        ("save", ["project.read", "templates.write"]),
        ("new", ["templates.read", "files.write"]),
        ("init", ["project.write"]),
    ]:
        actions.append({
            "id": "user." + name, "name": name, "description": "Test templates",
            "path": "probe.py", "sha256": hashlib.sha256(PROBE).hexdigest(),
            "permissions": permissions,
            "inputSchema": {"type": "object", "properties": {"mode": {"type": "string"}}},
        })
    (directory / "trusted.json").write_text(json.dumps({"actions": actions}), encoding="utf-8")


@contextmanager
def session(path):
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = str(probe.getsockname()[1])
    args = ["--port", port]
    client = [BIN / ("velto" + EXE), *args]

    def cli(op, *, success=True, **fields):
        call = subprocess.run([*client, op, "-"], input=json.dumps(fields),
                              capture_output=True, encoding="utf-8", timeout=15)
        msg = json.loads(call.stdout)
        assert msg["ok"] == success == (call.returncode == 0), msg
        return msg["result"] if success else msg

    def rpc(method, **fields):
        req = dict(jsonrpc="2.0", id=1, method=method, params=fields)
        reply = subprocess.run([*client, "mcp"], input=json.dumps(req) + "\n", check=True,
                               capture_output=True, encoding="utf-8", timeout=15)
        return json.loads(reply.stdout)["result"]

    def mcp(op, **fields):
        result = rpc("tools/call", name=op, arguments=fields)
        assert not result["isError"], result
        return json.loads(result["content"][0]["text"])["result"]

    with subprocess.Popen([BIN / ("velto-engine" + EXE), path, *args, "--settings",
                           "prefs/settings.json", "--actions", "trusted.json"], cwd=path.parent) as server:
        try:
            deadline = time.monotonic() + 20
            while True:
                assert server.poll() is None and time.monotonic() < deadline
                try:
                    with socket.create_connection(("127.0.0.1", int(port)), timeout=0.2):
                        break
                except OSError:
                    time.sleep(0.05)
            assert cli("describe")["tools"] == rpc("tools/list")["tools"]
            yield port, cli, mcp
        finally:
            server.kill()


def action(cli, name, error=None, mode=None, **fields):
    job = cli("execute_action", id="user." + name, arguments={"mode": mode or name}, **fields)["job"]
    deadline = time.monotonic() + 15
    while True:
        task = cli("get_actions_status", job=job)["tasks"][0]
        if task["state"] != "running":
            assert task["state"] == ("failed" if error else "completed"), task
            assert task.get("code") == error, task
            return task
        assert time.monotonic() < deadline, task
        time.sleep(0.05)


def verify_identity(original):
    with session(original) as (_, cli, mcp):
        document = cli("get")["document"]
        project = mcp("get_context", fields=["project"])["project"]
        key = project["id"]
        assert key == document["project"]["id"] and not project["id_persisted"]
        assert key != document["file"]
        assert mcp("describe_action", id="velto.persist_project_id")["permissions"] == ["project.write"]
        action(cli, "denied", "denied", "persist")
        preview = action(cli, "write", preview=True)
        assert preview["base_revision"] == document["revision"]
        assert preview["edits"] == [{"op": "persist_project_id"}]
        assert original.read_bytes() == SOURCE
        assert cli("get")["document"] == document
        expected = SOURCE.replace(b"velto 1", b"velto 1 id " + key.encode(), 1)
        for operation in ("transaction", "persist_project_id", "script"):
            if operation == "transaction":
                result = cli(operation, revision=preview["base_revision"], edits=preview["edits"])
            elif operation == "script":
                result = action(cli, "persist", revision=cli("source")["revision"])
                assert result["result"] == key
            else:
                result = mcp(operation, revision=cli("source")["revision"])
            assert original.read_bytes() == expected
            assert cli("get_context", fields=["project"])["project"] == dict(project, id_persisted=True)
            mcp("undo", revision=result["revision"])
            assert original.read_bytes() == SOURCE
        cli("save_copy", path="copy.velto", revision=cli("source")["revision"])
        copy = (original.parent / "copy.velto").read_bytes()
        assert copy.startswith(b"velto 1 id ") and copy != expected
        assert copy.split(b"\r\n", 1)[1] == SOURCE.split(b"\r\n", 1)[1]
        assert original.read_bytes() == SOURCE
        print("CLI, MCP, script grants, identity preview and undo passed")


def verify(directory):
    original = directory / "original.velto"
    original.write_bytes(SOURCE)
    trust(directory)
    verify_identity(original)
    with session(original) as (port, cli, mcp):
        initial = cli("get")
        revision = initial["revision"]
        assert cli("list_templates") == {"templates": []}
        cli("save_template", revision=revision, id="Band")
        assert mcp("list_templates") == {"templates": ["Band"]}
        assert mcp("get") == initial
        templates = directory / "prefs" / "templates"
        template, = templates.iterdir()
        assert template.read_bytes() == SOURCE
        (templates / "startup.py").write_text("raise RuntimeError()", encoding="utf-8")
        (templates / "trusted.json").write_text("{}", encoding="utf-8")
        first = mcp("new_from_template", revision=revision, id="Band", path="first.velto")
        first_id = cli("get")["document"]["project"]["id"]
        first_bytes = SOURCE.replace(b"velto 1", b"velto 1 id " + first_id.encode(), 1)
        second = cli("new_from_template", revision=first["revision"], id="Band", path="second.velto")
        second_id = mcp("get_context", fields=["project"])["project"]["id"]
        assert len({initial["document"]["project"]["id"], first_id, second_id}) == 3
        assert second["revision"] == revision + 2 and not second["status"]["can_undo"]
        edit = mcp("set_tempo", revision=second["revision"], tempo=142)
        cli("save_template", revision=edit["revision"], id="Band", success=False)
        cli("new_from_template", revision=edit["revision"], id="Band", path="first.velto", success=False)
        assert mcp("get")["document"]["file"].endswith("second.velto")
        assert cli("get_actions_status")["tasks"] == []
        assert (directory / "second.velto").read_bytes() != SOURCE
        assert (directory / "first.velto").read_bytes() == first_bytes
        assert template.read_bytes() == original.read_bytes() == SOURCE

    with session(directory / "second.velto") as (port, cli, mcp):
        project = mcp("get")["document"]["project"]
        assert project["tempo"] == 142 and project["id"] == second_id and project["id_persisted"]
        assert cli("list_templates") == {"templates": ["Band"]}
        assert (directory / "first.velto").read_bytes() == first_bytes
        assert template.read_bytes() == original.read_bytes() == SOURCE
        print("CLI, MCP, two independent projects and restart passed")

        cancel = cli("execute_action", id="user.save", arguments={"mode": "cancel"})
        assert cli("cancel_action", job=cancel["job"])["state"] == "cancelled"
        action(cli, "denied", "denied")
        action(cli, "save", "invalid", "mixed")
        action(cli, "save", "invalid", preview=True)
        assert cli("list_templates") == {"templates": ["Band"]}
        action(cli, "save")
        action(cli, "new", "invalid", preview=True)
        assert not (directory / "script.velto").exists()
        action(cli, "new")
        instance = directory / "script.velto"
        snapshot = instance.read_bytes()
        instance_id = cli("get")["document"]["project"]["id"]
        assert instance_id != second_id
        assert snapshot == (directory / "second.velto").read_bytes().replace(second_id.encode(), instance_id.encode(), 1)
        action(cli, "init")
        assert instance.read_bytes() != snapshot
        cli("undo", revision=cli("source")["revision"])
        assert instance.read_bytes() == snapshot
        print("Trusted script permissions, separate initialization and undo passed")
        if "--gui" in sys.argv:
            subprocess.run(["cargo", "test", "--locked", "-p", "velto-ui",
                            "live_template_menu", "--", "--ignored"],
                           cwd=ROOT, env={**os.environ, "VELTO_TEMPLATE_PORT": port}, check=True)
            menu_id = cli("get")["document"]["project"]["id"]
            assert menu_id != instance_id
            assert (directory / "menu.velto").read_bytes() == snapshot.replace(instance_id.encode(), menu_id.encode(), 1)
            print("Headless File menu passed")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temp:
        verify(Path(temp))
