"""Exercise input presets through the CLI and MCP with an isolated engine."""

from contextlib import contextmanager
import hashlib
import json
from pathlib import Path
import re
from tempfile import TemporaryDirectory

from isolated_session import ROOT, package_fixture, session, working_source


PROJECT = b"""velto 1 id input_presets_test
title "Input presets"
tempo 120
meter 4/4
bars 1
track keys "Keys"
end
finish
"""
FACTORY = "velto"
FL = "fl_studio"
BUNDLED = ("bitwig", "cubase", FL, "live", "logic_pro", "pro_tools", "reaper", "studio_one")
PERSONAL = "local.input"
IMPORTED = "local.imported"
PRIVATE_ACTION = "user.private_input_preset"
UNREGISTERED_ACTION = "user.unregistered_input_preset"
HISTORY = ("can_undo", "can_redo")


def fixture(folder, source=PROJECT):
    folder.mkdir()
    project = package_fixture(folder / "presets.veltopack", source)
    return project, folder / "prefs" / "settings.json"


@contextmanager
def checked_session(project, settings, *, actions=None, seed_history=False):
    with session(project, actions=actions) as (_, cli, mcp):
        initial = cli("get")
        assert project.samefile(initial["document"]["file"]) and not initial["document"]["error"], initial
        assert settings.samefile(initial["settings_file"]) and not initial["settings_error"], initial
        assert not any(initial["status"][field] for field in HISTORY), initial["status"]
        if seed_history:
            first = cli("set_tempo", revision=initial["revision"], tempo=123)
            second = cli("set_tempo", revision=first["revision"], tempo=127)
            cli("undo", revision=second["revision"])

        before = cli("get")
        source = working_source(project).read_bytes()
        assert before["document"]["source"].encode("utf-8") == source
        assert all(before["status"][field] == seed_history for field in HISTORY), before["status"]
        yield cli, mcp

        after = mcp("get")
        assert after["revision"] == before["revision"] and after["document"] == before["document"], after
        assert working_source(project).read_bytes() == source
        assert all(after["status"][field] == seed_history for field in HISTORY), after["status"]
        if seed_history:
            undone = cli("undo", revision=after["revision"])
            assert working_source(project).read_bytes() == PROJECT
            redone = mcp("redo", revision=undone["revision"])
            assert working_source(project).read_bytes() == source
            mcp("redo", revision=redone["revision"])
            assert mcp("get")["document"]["project"]["tempo"] == 127
            cli("save_package", revision=cli("source")["revision"])


def read(cli, mcp, **query):
    result = cli("get_keymaps", **query)
    assert result == mcp("get_keymaps", **query), query
    return result


def write(client, action, **change):
    current = client("get_keymaps")
    return client("set_keymap", settings_version=current["settings_version"],
                  change=dict(action=action, **change))


def check_active(cli, mcp, keyboard, mouse, *, keys=None, buttons=None):
    view = read(cli, mcp)
    assert (view["active"], view["active_mouse"]) == (keyboard, mouse), view
    prefs = mcp("get_settings")
    assert not prefs["settings_error"] and prefs["settings_version"] == view["settings_version"], prefs
    desktop = prefs["settings"]["desktop"]
    for field, preview, expected in (("keys", "preview", keys), ("mouse_bindings", "mouse_preview", buttons)):
        rows = view[preview]["keys"]
        assert rows == desktop[field], (field, rows, desktop[field])
        if expected is not None:
            assert rows == expected, (field, rows, expected)
    return view


def check_resource_rows(actual, expected):
    resources = {row["id"]: row for row in expected}
    rows = [{field: row[field] for field in resources[row["id"]]}
            for row in actual if row["id"] in resources]
    assert rows == expected, (rows, expected)


def check_bundled(cli, mcp, settings):
    disk = settings.read_bytes()
    initial = read(cli, mcp)
    assert (initial["active"], initial["active_mouse"]) == (FACTORY, FACTORY), initial
    catalog = {p["id"]: p for p in initial["presets"] if p["builtin"]}
    assert catalog.keys() >= {FACTORY, *BUNDLED}, catalog
    defaults = json.loads((ROOT / "assets" / "mouse.json").read_text(encoding="utf-8"))
    factory_buttons = initial["mouse_preview"]["keys"]
    assert len(factory_buttons) == len(defaults)
    check_resource_rows(factory_buttons, defaults)

    previews = {}
    for preset_id in BUNDLED:
        resource = ROOT / "assets" / "keymaps" / f"{preset_id}.json"
        preset = json.loads(resource.read_text(encoding="utf-8"))
        assert preset["keys"] and preset["mouse"], preset_id
        entry = catalog[preset_id]
        assert (entry["name"], entry["version"]) == (preset["name"], preset["version"]), entry
        view = read(cli, mcp, id=preset_id)
        check_resource_rows(view["preview"]["keys"], preset["keys"])
        buttons = view["mouse_preview"]["keys"]
        assert len(buttons) == len(preset["mouse"]), preset_id
        check_resource_rows(buttons, preset["mouse"])
        assert view["settings_version"] == initial["settings_version"], preset_id
        previews[preset_id] = view
    assert settings.read_bytes() == disk

    fl = previews[FL]
    for key, command, target in (("left", "note.create_at_pointer", "empty_roll"),
                                 ("right", "note.delete_at_pointer", "note")):
        row, = [b for b in fl["mouse_preview"]["keys"] if b["key"] == key and b["command"] == command]
        assert re.search(rf"\bmouseTarget\s*==\s*{target}\b", row["when"]), row
        assert row["enabled"] and row["trigger"] == "press" and row["id"] not in fl["mouse_unavailable"], row
    return previews


def clone_and_edit(cli, mcp, settings, previews):
    live_keys = previews["live"]["preview"]["keys"]
    fl_buttons = previews[FL]["mouse_preview"]["keys"]
    factory_buttons = read(cli, mcp)["mouse_preview"]["keys"]
    write(cli, "switch", id="live", scope="keyboard")
    check_active(cli, mcp, "live", FACTORY, keys=live_keys, buttons=factory_buttons)
    write(mcp, "switch", id=FL, scope="mouse")
    check_active(cli, mcp, "live", FL, keys=live_keys, buttons=fl_buttons)

    write(cli, "clone", id=FL, new_id=PERSONAL, name="Personal input", inherit=True)
    clone = read(cli, mcp, id=PERSONAL)
    assert clone["preset"]["base"]["id"] == FL and clone["mouse_preview"]["keys"] == fl_buttons, clone
    write(mcp, "switch", id=PERSONAL)
    current = check_active(cli, mcp, PERSONAL, PERSONAL, keys=clone["preview"]["keys"], buttons=fl_buttons)
    keys = current["preview"]["keys"]
    create, = [row for row in fl_buttons if row["key"] == "left" and row["command"] == "note.create_at_pointer"]
    delete, = [row for row in fl_buttons if row["key"] == "right" and row["command"] == "note.delete_at_pointer"]
    rebound = [dict(row, key="ctrl+alt+shift+left") if row["id"] == create["id"] else row for row in fl_buttons]
    write(cli, "replace_mouse", mouse=rebound)
    edited = check_active(cli, mcp, PERSONAL, PERSONAL, keys=keys, buttons=rebound)
    assert edited["settings_version"] != current["settings_version"]
    assert edited["mouse_preview"]["sources"][create["id"]] == "user", edited["mouse_preview"]

    shortened = [row for row in rebound if row["id"] != delete["id"]]
    disk = settings.read_bytes()
    for client in (cli, mcp):
        stale = client("set_keymap", settings_version=current["settings_version"], success=False,
                       change=dict(action="replace_mouse", mouse=shortened))
        assert stale["code"] == "conflict", stale
    assert settings.read_bytes() == disk
    check_active(cli, mcp, PERSONAL, PERSONAL, keys=keys, buttons=rebound)

    write(mcp, "replace_mouse", mouse=shortened)
    check_active(cli, mcp, PERSONAL, PERSONAL, keys=keys, buttons=shortened)
    assert read(cli, mcp, id=FL)["mouse_preview"]["keys"] == fl_buttons
    return keys, shortened


def reimport(cli, mcp, settings, keys, buttons):
    exported = read(cli, mcp, id=PERSONAL, flatten=True)["preset"]
    assert exported["keys"] == keys and exported["mouse"] == buttons and not exported.get("base"), exported
    path = settings.parent / "exported-input.json"
    path.write_text(json.dumps(exported), encoding="utf-8")
    imported = json.loads(path.read_text(encoding="utf-8"))
    imported.update(id=IMPORTED, name="Imported input")
    disk = settings.read_bytes()
    preview = read(cli, mcp, preset=imported)
    assert preview["preview"]["keys"] == keys and preview["mouse_preview"]["keys"] == buttons, preview
    assert settings.read_bytes() == disk
    write(mcp, "save", preset=imported)
    check_active(cli, mcp, PERSONAL, PERSONAL, keys=keys, buttons=buttons)


def private_manifest(folder):
    script = folder / "private.py"
    source = b'def run(ctx):\n    raise RuntimeError("Preset tests must not run this script")\n'
    script.write_bytes(source)
    manifest = folder / "actions.json"
    manifest.write_text(json.dumps({"actions": [dict(
        id=PRIVATE_ACTION, name="Private input action", description="A local action for testing preset permissions",
        path=script.name, sha256=hashlib.sha256(source).hexdigest(), expose_to_mcp=False,
    )]}), encoding="utf-8")
    return manifest


def check_permissions(cli, mcp, settings, keys, buttons):
    private = dict(id="private-action", key="alt+right", command=PRIVATE_ACTION, when="mouseTarget == note")
    unknown = dict(private, id="unregistered-action", command=UNREGISTERED_ACTION)
    preset = dict(schema=1, id="local.untrusted", name="Untrusted input", version=1, keys=[], mouse=[unknown])
    before = cli("list_actions")
    assert PRIVATE_ACTION in {action["id"] for action in before["actions"]}, before
    disk = settings.read_bytes()
    state = mcp("get_keymaps")
    changes = (dict(action="replace_mouse", mouse=[private]),
               dict(action="save", preset=dict(preset, mouse=[private])))
    for change in changes:
        rejected = mcp("set_keymap", settings_version=state["settings_version"], change=change, success=False)
        assert rejected["code"] == "denied", rejected
    assert settings.read_bytes() == disk

    write(mcp, "save", preset=preset)
    preview = read(cli, mcp, id=preset["id"])
    assert unknown["id"] in preview["mouse_unavailable"], preview
    check_active(cli, mcp, PERSONAL, PERSONAL, keys=keys, buttons=buttons)
    write(cli, "switch", id=preset["id"], scope="mouse")
    assert unknown["id"] in read(cli, mcp)["mouse_unavailable"]
    assert cli("list_actions") == before
    for client, action in ((cli, UNREGISTERED_ACTION), (mcp, UNREGISTERED_ACTION), (mcp, PRIVATE_ACTION)):
        rejected = client("execute_action", id=action, arguments={}, success=False)
        assert rejected["code"] == "denied", rejected
    assert not cli("get_actions_status")["tasks"]
    write(mcp, "switch", id=PERSONAL, scope="mouse")


def check_mouse_defaults(folder, *, cleared):
    project, settings = fixture(folder)
    settings.parent.mkdir()
    desktop = dict(keymaps=dict(active=FL), keys=[])
    if cleared:
        desktop["mouse_bindings"] = []
    settings.write_text(json.dumps(dict(language="en", desktop=desktop)), encoding="utf-8")
    keyboard = dict(schema=1, id="local.keyboard", name="Keyboard only", version=1, keys=[])
    with checked_session(project, settings) as (cli, mcp):
        state = read(cli, mcp)
        buttons = state["mouse_preview"]["keys"]
        defaults = json.loads((ROOT / "assets" / "mouse.json").read_text(encoding="utf-8"))
        assert len(buttons) == (0 if cleared else len(defaults)), buttons
        if not cleared:
            check_resource_rows(buttons, defaults)
        check_active(cli, mcp, FL, FACTORY, keys=[], buttons=buttons)
        write(cli, "save", preset=keyboard)
        write(mcp, "switch", id=keyboard["id"])
        state = read(cli, mcp)
        assert state["active"] == keyboard["id"], state
        active_mouse = state["active_mouse"]
        check_active(cli, mcp, keyboard["id"], active_mouse, keys=[], buttons=buttons)
    with checked_session(project, settings) as (cli, mcp):
        check_active(cli, mcp, keyboard["id"], active_mouse, keys=[], buttons=buttons)


def check_roll_undo(folder):
    """Replay the two edit requests emitted by the FL Studio roll gesture tests."""
    initial = PROJECT.replace(b'end\nfinish', b'    clip a 1:1 phrase\nend\n'
                                              b'pattern phrase 1\n    note 1:1 60 0.5 96 id existing\nend\nfinish')
    project, _ = fixture(folder, initial)
    with session(project) as (_, cli, mcp):
        write(cli, "switch", id=FL, scope="both")
        revision = cli("get")["revision"]
        target = dict(track="keys", clip="a")
        add = cli("edit_note", revision=revision, action="add", start=2, midi=60,
                  length=0.5, velocity=100, **target)
        added = working_source(project).read_bytes()
        assert added != initial
        original, hit = cli("get")["document"]["project"]["tracks"][0]["clips"][0]["notes"]
        assert original["start"] == 0 and hit["start"] == 2
        remove = mcp("edit_note", revision=add["revision"], action="delete", note_id=hit["id"], **target)
        remaining = cli("get")["document"]["project"]["tracks"][0]["clips"][0]["notes"]
        assert remaining == [original], remaining
        undo = cli("undo", revision=remove["revision"])
        assert working_source(project).read_bytes() == added
        mcp("undo", revision=undo["revision"])
        assert working_source(project).read_bytes() == initial
        assert not cli("get")["status"]["can_undo"]


def main(root):
    check_roll_undo(root / "roll")
    project, settings = fixture(root / "presets")
    actions = private_manifest(project.parent)
    with checked_session(project, settings, actions=actions, seed_history=True) as (cli, mcp):
        previews = check_bundled(cli, mcp, settings)
        keys, buttons = clone_and_edit(cli, mcp, settings, previews)
        reimport(cli, mcp, settings, keys, buttons)
        check_permissions(cli, mcp, settings, keys, buttons)
        write(cli, "replace_mouse", mouse=[])
        check_active(cli, mcp, PERSONAL, PERSONAL, keys=keys, buttons=[])
        assert read(cli, mcp, id=PERSONAL, flatten=True)["preset"]["mouse"] == []

    with checked_session(project, settings) as (cli, mcp):
        check_active(cli, mcp, PERSONAL, PERSONAL, keys=keys, buttons=[])
        write(mcp, "switch", id=IMPORTED, scope="both")
        check_active(cli, mcp, IMPORTED, IMPORTED, keys=keys, buttons=buttons)
        write(cli, "switch", id=PERSONAL, scope="both")
        check_active(cli, mcp, PERSONAL, PERSONAL, keys=keys, buttons=[])

    check_mouse_defaults(root / "missing-mouse", cleared=False)
    check_mouse_defaults(root / "cleared-mouse", cleared=True)
    print("PASS: input presets, scoped switches, portable edits, mouse defaults and MCP permissions")


if __name__ == "__main__":
    with TemporaryDirectory(prefix="Velto input presets ") as folder:
        main(Path(folder).resolve())
