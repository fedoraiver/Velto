"""Check local keyboard presets across the CLI, MCP bridge and trusted Python worker."""
from contextlib import contextmanager
import hashlib
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import time

from isolated_session import package_fixture, session, working_source


PROJECT = b"""velto 1 id keymap_test
title "Keyboard preferences"
tempo 120
meter 4/4
bars 1
track keys "Keys"
end
finish
"""
PRESET = dict(schema=1, id="local.test", name="Local shortcuts", version=1, keys=[
    dict(id="preferences", key="Ctrl+K Ctrl+S", command="velto.settings", when="panel == piano"),
    dict(id="inspect", key="Alt+I", command="velto.inspector", when="panel == mixer"),
])
SCRIPT = b"""def run(ctx, command, key=None, settings_version=None):
    view = ctx.keyboard.get_keymaps(command=command)
    if key is not None:
        match, = view.preview["keys"]
        rows = [dict(row, key=key) if row.id == match.id else row
                for row in view.preset["keys"]]
        ctx.keyboard.set_keymap(settings_version or view.settings_version, "replace", keys=rows)
    return view
"""


def manifest(folder):
    script = folder / "shortcuts.py"
    script.write_bytes(SCRIPT)
    actions = []
    for name, grants in [
        ("no_read", []),
        ("read", ["ui.read"]),
        ("edit", ["ui.read", "keyboard.write"]),
    ]:
        actions.append(dict(
            id="user." + name, name=name, description="Inspect or update one shortcut",
            path=script.name, sha256=hashlib.sha256(SCRIPT).hexdigest(), permissions=grants,
            expose_to_mcp=name == "read", timeout_ms=30000,
            inputSchema={"type": "object", "required": ["command"], "properties": {
                field: {"type": "string"} for field in ("command", "key", "settings_version")
            }}))
    path = folder / "trusted.json"
    path.write_bytes(json.dumps({"actions": actions}).encode())
    return path


def run_script(client, name, *, error=None, **arguments):
    job = client("execute_action", id="user." + name, arguments=arguments)["job"]
    deadline = time.monotonic() + 35
    while True:
        task, = client("get_actions_status", job=job)["tasks"]
        if task["state"] != "running":
            break
        if time.monotonic() >= deadline:
            raise TimeoutError(task)
        time.sleep(0.05)
    assert task["job"] == job, task
    if error:
        assert task["state"] == "failed" and task["code"] == error, task
    else:
        assert task["state"] == "completed", task
    return task


@contextmanager
def checked_session(project, actions=None):
    with session(project, actions=actions) as (_, cli, mcp):
        before = cli("get")
        settings = project.parent / "prefs" / "settings.json"
        assert project.samefile(before["document"]["file"]) and not before["document"]["error"]
        assert settings.samefile(before["settings_file"]) and not before["settings_error"]
        assert before["document"]["source"].encode() == working_source(project).read_bytes() == PROJECT
        yield cli, mcp, settings
        after = mcp("get")
        assert after["revision"] == before["revision"] and after["document"] == before["document"]
        assert working_source(project).read_bytes() == PROJECT
        for state in (before, after):
            assert not state["status"]["can_undo"] and not state["status"]["can_redo"]


def check_active(cli, mcp, keys):
    view = cli("get_keymaps")
    assert view == mcp("get_keymaps")
    assert view["active"] == view["preset"]["id"] == PRESET["id"]
    assert view["preview"]["keys"] == view["preset"]["keys"] == keys, view
    prefs = mcp("get_settings")
    assert not prefs["settings_error"], prefs
    assert prefs["settings"]["desktop"]["keys"] == keys, prefs
    assert prefs["settings_version"] == view["settings_version"]
    return view["settings_version"]


def install(cli, mcp, settings):
    assert {"get_keymaps", "set_keymap"} <= {t["name"] for t in cli("describe")["tools"]}
    # Start without portable bindings that a switch could carry over from another preset.
    empty = cli("set_keymap", settings_version=cli("get_keymaps")["settings_version"],
                change=dict(action="replace", keys=[]))
    disk = settings.read_bytes()
    preview = mcp("get_keymaps", preset=PRESET)
    assert preview == cli("get_keymaps", preset=PRESET)
    rows = preview["preview"]["keys"]
    assert [{k: row[k] for k in ("id", "key", "command", "when")} for row in rows] == PRESET["keys"]
    assert preview["settings_version"] == empty["settings_version"]
    assert cli("get_keymaps", id=PRESET["id"], success=False)["code"] == "invalid"
    assert settings.read_bytes() == disk

    saved = cli("set_keymap", settings_version=preview["settings_version"],
                change=dict(action="save", preset=PRESET))
    assert saved["active"] == empty["active"]
    assert mcp("get_keymaps", id=PRESET["id"])["preview"]["keys"] == rows
    switched = mcp("set_keymap", settings_version=saved["settings_version"],
                   change=dict(action="switch", id=PRESET["id"]))
    version = check_active(cli, mcp, rows)
    assert version == switched["settings_version"]
    return rows


def edit(cli, mcp, settings, first, second):
    query = dict(command=first["command"])
    found = mcp("get_keymaps", **query)
    assert found == cli("get_keymaps", **query) and found["preview"]["keys"] == [first]
    reader = run_script(mcp, "read", **query)
    assert reader["result"] == found
    changed = dict(first, key="Ctrl+K Ctrl+U")
    task = run_script(cli, "edit", key=changed["key"], **query)
    assert task["result"] == found
    version = check_active(cli, mcp, [changed, second])
    assert task["keyboard"]["settings_version"] == version != found["settings_version"]

    disk = settings.read_bytes()
    remove = dict(action="replace", keys=[changed])
    for client in (cli, mcp):
        stale = client("set_keymap", settings_version=found["settings_version"],
                       change=remove, success=False)
        assert stale["code"] == "conflict", stale
    run_script(cli, "edit", key=first["key"], settings_version=found["settings_version"],
               error="conflict", **query)
    denied = run_script(cli, "no_read", error="worker", **query)
    assert "permission denied" in denied["error"], denied
    run_script(mcp, "read", key=first["key"], error="denied", **query)
    private = dict(changed, command="user.edit", args=query)
    denied = mcp("set_keymap", settings_version=version, success=False,
                 change=dict(action="replace", keys=[private]))
    assert denied["code"] == "denied", denied
    assert settings.read_bytes() == disk
    assert check_active(cli, mcp, [changed, second]) == version

    mcp("set_keymap", settings_version=version, change=remove)
    assert cli("get_keymaps", command=second["command"])["preview"]["keys"] == []
    check_active(cli, mcp, [changed])
    return changed


def main(folder):
    project = package_fixture(folder / "shortcuts.veltopack", PROJECT)
    with checked_session(project, manifest(folder)) as (cli, mcp, settings):
        rows = install(cli, mcp, settings)
        changed = edit(cli, mcp, settings, *rows)
    with checked_session(project) as (cli, mcp, _):
        version = check_active(cli, mcp, [changed])
        cli("set_keymap", settings_version=version, change=dict(action="replace", keys=[]))
        check_active(cli, mcp, [])
    with checked_session(project) as (cli, mcp, _):
        check_active(cli, mcp, [])
    print("PASS: keyboard preset edits, permissions, conflicts and empty bindings across restarts")


if __name__ == "__main__":
    with TemporaryDirectory(prefix="Velto keymaps ") as root:
        main(Path(root).resolve())
