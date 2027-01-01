"""Exercise editor requests over CLI and MCP in disposable, silent package sessions.

Run on both desktops. Use --emit NAME.veltopack on one and --peer NAME.veltopack
on the other to check a transferred archive against the local CRLF result.
"""
import argparse
from hashlib import sha256
import json
from pathlib import Path
import re
from tempfile import TemporaryDirectory

from isolated_session import package_fixture, package_members, session, working_source


SOURCE = """velto 1 id editor_fixture
title "Étude 02"
tempo 120
meter 4/4
bars 4
track keys "Keys"
  clip a 1:1 phrase
end
track other "Bus"
end
pattern phrase 1
  note 1:1 60 1 80 id tone // source event
  note 1:3 62 0.25 90 id step
end
finish
"""
HISTORY = dict(storage="adjacent")
CLEARED = dict(keys=[], mouse_bindings=[], zoom_bindings=[], history=HISTORY)


def preferences(root):
    folder = root / "prefs"
    folder.mkdir()
    settings = dict(language="en", backups=dict(enabled=False), desktop=dict(history=HISTORY))
    (folder / "settings.json").write_text(json.dumps(settings), encoding="utf-8")


def commands(clip):
    update = dict(op="edit_note", action="update", track="keys", clip=clip["uid"])
    tone, step = clip["notes"]
    return [
        dict(op="edit_clip", action="update", track="keys", clip=clip["id"], start=4),
        dict(update, note_id=tone["id"], start=0.5, velocity=101),
        dict(update, note_id=step["id"], velocity=127),
        dict(op="set_parameter", address="track:other:mute", value=True),
        dict(op="edit_curves", changes=[
            dict(action="add_source", source=dict(
                id="rise", length=2, points=[dict(id="lo", beat=0, value=0),
                                            dict(id="hi", beat=2, value=1)])),
            dict(action="add_instance", instance=dict(
                id="level", source="rise", start=0, length=4, target="track:keys:gain",
                transform={"id": "map_level", "from": -18, "to": 0})),
        ]),
    ]


def check_edits(project, original):
    keys, bus = project["tracks"]
    assert keys["id"] == "keys" and bus["id"] == "other" and bus["mute"]
    [clip] = keys["clips"]
    assert clip["uid"] == original["uid"] and clip["start"] == 4
    assert [(n["id"], n["source_id"]) for n in clip["notes"]] == [
        (n["id"], n["source_id"]) for n in original["notes"]]
    assert [(n["start"], n["velocity"]) for n in clip["notes"]] == [(0.5, 101), (2, 127)]


def edit_and_pack(root, newline):
    preferences(root)
    initial = SOURCE.replace("\n", newline).encode()
    package = package_fixture(root / "Étude 02.veltopack", initial)
    source = working_source(package)
    output = root / "Editor copy.veltopack"
    with session(package) as (_, cli, mcp):
        state = cli("get")
        revision = state["revision"]
        [clip] = state["document"]["project"]["tracks"][0]["clips"]
        cli("set_settings", desktop=CLEARED)
        mcp("set_settings", language="zh")
        assert cli("get_settings")["settings"]["desktop"] == CLEARED
        assert mcp("get_settings")["settings"]["language"] == "zh"
        selection = dict(track="keys", clip=clip["uid"], note_ids=[clip["notes"][0]["id"]])
        copied = mcp("execute_action", id="note.copy", revision=revision, selection=selection)
        note = dict(offset=0, length=1, midi=60, velocity=80)
        assert copied == dict(revision=revision, clipboard=dict(version=1, notes=[note]))

        batch = dict(revision=revision, edits=commands(clip))
        preview = cli("preview_transaction", **batch)
        assert preview == mcp("preview_transaction", **batch)
        assert preview["preview"] and preview["changed"] and preview["count"] == len(batch["edits"])
        check_edits(preview["project"], clip)
        unchanged = mcp("get")
        assert unchanged["document"] == state["document"] and source.read_bytes() == initial
        assert not unchanged["status"]["can_undo"]
        committed = mcp("transaction", **batch)
        assert committed["revision"] == revision + 1
        assert cli("transaction", success=False, **batch)["code"] == "conflict"
        edited = preview["source"].encode()
        assert source.read_bytes() == edited and cli("get")["document"]["project"] == preview["project"]
        assert b"// source event" in edited and 'title "Étude 02"'.encode() in edited
        assert edited == newline.encode().join([*edited.splitlines(), b""])
        undone = cli("undo", revision=committed["revision"])
        assert source.read_bytes() == initial and not mcp("get")["status"]["can_undo"]
        redone = mcp("redo", revision=undone["revision"])
        assert source.read_bytes() == edited

        request = dict(revision=redone["revision"], path=str(output), media_mode="copy")
        plan = mcp("pack_project", **request)
        assert not plan["created"] and not output.exists()
        result = cli("pack_project", preview_id=plan["preview_id"], **request)
        assert result["created"] and result["project_id"] != "editor_fixture"
        assert mcp("get")["revision"] == redone["revision"] and source.read_bytes() == edited
        assert cli("get_settings")["settings"]["desktop"] == CLEARED
    assert package_members(package) == {"project.velto": initial}
    packed = edited.replace(b"id editor_fixture", b"id " + result["project_id"].encode(), 1)
    assert package_members(output)["project.velto"] == packed
    return output, clip


def comparable(package):
    """Compare the complete fixture, allowing only the copy's fresh project identity."""
    files = package_members(package)
    text = files.pop("project.velto")
    header = re.fullmatch(rb"velto 1 id (p_[0-9a-f]{32})", text.splitlines()[0])
    if not header:
        raise ValueError("Expected a packed editor fixture")
    pool = None
    if files:
        owner = sha256(b"project:" + header[1]).hexdigest()
        pool = json.loads(files.pop(f".velto-resources/pool-{owner}.json"))
        if files or pool.pop("owner") != owner:
            raise ValueError("Unexpected package members or resource owner")
    return text[header.end():], pool


def reopen(output, clip, peer=None):
    with TemporaryDirectory() as temp:
        root = Path(temp).resolve()
        preferences(root)
        copy = root / "Relocated étude.veltopack"
        data = (peer or output).read_bytes()
        copy.write_bytes(data)
        if comparable(copy) != comparable(output):
            raise ValueError("The transferred editor fixture differs from the local one")
        text = package_members(copy)["project.velto"]
        with session(copy) as (_, cli, mcp):
            state = mcp("get")
            assert state["document"]["source"].encode() == text
            assert state["document"]["project"]["id"].encode() == text.splitlines()[0].split()[-1]
            assert not state["status"]["can_undo"] and not state["status"]["can_redo"]
            settings = cli("get_settings")["settings"]
            assert settings["language"] == "en" and settings["desktop"] == dict(history=HISTORY)
            check_edits(state["document"]["project"], clip)
            assert mcp("sample_curve", address="track:keys:gain", beat=2)["value"] == -9
            changed = cli("edit_note", revision=state["revision"], action="update", track="keys",
                          clip=clip["uid"], note_id=clip["notes"][0]["id"], velocity=87)
            assert working_source(copy).read_bytes() != text
            mcp("undo", revision=changed["revision"])
            assert working_source(copy).read_bytes() == text
        assert copy.read_bytes() == data


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--emit", type=Path, help="write the CRLF fixture to a new .veltopack")
    parser.add_argument("--peer", type=Path, help="check a copy produced by --emit on the other OS")
    args = parser.parse_args()
    for path in (args.emit, args.peer):
        if path and path.suffix.lower() != ".veltopack":
            parser.error("Expected a .veltopack path")
    for newline in ("\n", "\r\n"):
        with TemporaryDirectory() as temp:
            output, clip = edit_and_pack(Path(temp).resolve(), newline)
            reopen(output, clip)
            if newline == "\r\n":
                if args.peer:
                    reopen(output, clip, args.peer)
                if args.emit:
                    with args.emit.open("xb") as archive:
                        archive.write(output.read_bytes())
    print("PASS: editor CLI/MCP transactions, undo, settings and portable packages")


if __name__ == "__main__":
    main()
