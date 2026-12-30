"""Exercise project templates in isolated sessions after building velto-cli and velto-engine."""
import hashlib
import json
import os
from pathlib import Path
import sys
import tempfile
import time

from isolated_session import (package_fixture, package_members, run_case, session, test_programs,
                              working_source)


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
        ctx.actions.invoke("velto.new_from_template", id="Script", path="script.veltopack")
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


def verify_identity(package):
    original = working_source(package)
    with session(package, actions="trusted.json") as (_, cli, mcp):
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
        target = package.with_name("copy.veltopack")
        fields = dict(path=str(target), revision=cli("source")["revision"], media_mode="copy")
        plan = cli("pack_project", **fields)
        assert not plan["created"] and not target.exists()
        assert mcp("pack_project", preview_id=plan["preview_id"], **fields)["created"]
        copy = package_members(target)["project.velto"]
        assert copy.startswith(b"velto 1 id ") and copy != expected
        assert copy.split(b"\r\n", 1)[1] == SOURCE.split(b"\r\n", 1)[1]
        assert original.read_bytes() == SOURCE
        print("CLI, MCP, script grants, identity preview and undo passed")


def verify(directory):
    original = package_fixture(directory / "original.veltopack", SOURCE)
    trust(directory)
    verify_identity(original)
    with session(original, actions="trusted.json") as (_, cli, mcp):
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
        first = directory / "first.veltopack"
        second = directory / "second.veltopack"
        for call, destination in ((mcp, first), (cli, second)):
            made = call("new_from_template", revision=revision, id="Band", path=str(destination))
            assert made["created"] and made["revision"] == revision
            assert Path(made["project"]).is_absolute() and destination.samefile(made["project"])
            assert cli("get")["document"] == initial["document"]
        first_bytes = package_members(first)["project.velto"]
        first_id = first_bytes.splitlines()[0].split()[-1].decode()
        assert first_bytes == SOURCE.replace(b"velto 1", b"velto 1 id " + first_id.encode(), 1)
        assert template.read_bytes() == working_source(original).read_bytes() == SOURCE

    with session(second) as (_, cli, mcp):
        state = cli("get")
        second_id = state["document"]["project"]["id"]
        assert len({initial["document"]["project"]["id"], first_id, second_id}) == 3
        assert not state["status"]["can_undo"]
        edit = mcp("set_tempo", revision=state["revision"], tempo=142)
        cli("save_template", revision=edit["revision"], id="Band", success=False)
        cli("new_from_template", revision=edit["revision"], id="Band", path=str(first), success=False)
        assert second.samefile(mcp("get")["document"]["file"])
        assert cli("get_actions_status")["tasks"] == []
        cli("save_package", revision=edit["revision"])
        assert package_members(first)["project.velto"] == first_bytes
        assert template.read_bytes() == package_members(original)["project.velto"] == SOURCE

    with session(second, actions="trusted.json") as (_, cli, mcp):
        project = mcp("get")["document"]["project"]
        assert project["tempo"] == 142 and project["id"] == second_id and project["id_persisted"]
        assert cli("list_templates") == {"templates": ["Band"]}
        assert package_members(first)["project.velto"] == first_bytes
        assert template.read_bytes() == package_members(original)["project.velto"] == SOURCE
        print("CLI, MCP, two independent projects and restart passed")

        cancel = cli("execute_action", id="user.save", arguments={"mode": "cancel"})
        assert cli("cancel_action", job=cancel["job"])["state"] == "cancelled"
        action(cli, "denied", "denied")
        action(cli, "save", "invalid", "mixed")
        action(cli, "save", "invalid", preview=True)
        assert cli("list_templates") == {"templates": ["Band"]}
        action(cli, "save")
        action(cli, "new", "invalid", preview=True)
        instance = directory / "script.veltopack"
        assert not instance.exists()
        action(cli, "new")
        assert second.samefile(cli("get")["document"]["file"])
        snapshot = package_members(instance)["project.velto"]

    with session(instance, actions="trusted.json") as (port, cli, mcp):
        instance_id = cli("get")["document"]["project"]["id"]
        assert instance_id != second_id
        expected = package_members(second)["project.velto"].replace(second_id.encode(), instance_id.encode(), 1)
        assert snapshot == expected
        action(cli, "init")
        assert working_source(instance).read_bytes() != snapshot
        cli("undo", revision=cli("source")["revision"])
        assert working_source(instance).read_bytes() == snapshot
        print("Trusted script permissions, separate initialization and undo passed")
        if "--gui" in sys.argv:
            run_case("velto-ui", "editor::live_tests::live_template_menu", "--ignored",
                     env={**os.environ, "VELTO_TEMPLATE_PORT": port})
            assert instance.samefile(cli("get")["document"]["file"])
            menu = package_members(directory / "menu.veltopack")["project.velto"]
            menu_id = menu.splitlines()[0].split()[-1]
            assert menu_id != instance_id.encode()
            assert menu == snapshot.replace(instance_id.encode(), menu_id, 1)
            print("Headless File menu passed")


if __name__ == "__main__":
    if "--gui" in sys.argv:
        test_programs()
    with tempfile.TemporaryDirectory() as temp:
        verify(Path(temp))
