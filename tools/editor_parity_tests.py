"""Exercise editor requests over CLI and MCP in disposable, silent package sessions.

Use one --batch on both desktops. Exchange each --emit archive together
with its .json sidecar. Each --peer run verifies only one transfer direction.
"""
import argparse
from hashlib import sha256
import json
from pathlib import Path
import re
import os
import platform
from tempfile import TemporaryDirectory

from isolated_session import BIN, EXE, package_fixture, package_members, session, working_source
from platform_parity import HOSTS, batch_id, check_host, command, require, revision, unique_object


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


def reopen(output, clip, data=None):
    with TemporaryDirectory() as temp:
        root = Path(temp).resolve()
        preferences(root)
        copy = root / "Relocated étude.veltopack"
        if data is None:
            data = output.read_bytes()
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


def sidecar(path):
    return path.with_name(path.name + ".json")


def provenance(batch):
    batch_id(batch)
    baseline = revision()
    lane = "macos-arm64" if platform.system() == "Darwin" else "windows-x64"
    host = check_host(lane, platform.system(), platform.machine(), command("rustc", "-vV"))
    require(os.environ.get("CARGO_BUILD_TARGET", host) == host, "Expected a native build target")
    # Tie the exact two executables used by isolated_session to this checkout.
    build_log = command("cargo", "build", "--offline", "--locked", "--bins", "-p", "velto",
                        "-p", "velto-engine", "--message-format=json-render-diagnostics")
    paths = {Path(item["executable"]).resolve() for item in map(json.loads, build_log.splitlines())
             if item["reason"] == "compiler-artifact" and item.get("executable")}
    binaries = {}
    build = None
    for name in ("velto-engine", "velto-cli"):
        exe = BIN / (name + EXE)
        require(exe.resolve() in paths, f"Wrong Cargo executable for {name}")
        info = json.loads(command(exe, "--build-info"), object_pairs_hook=unique_object)
        require(build is None or info == build, "Engine and CLI build IDs differ")
        build = info
        binaries[name] = sha256(exe.read_bytes()).hexdigest()
    result = {**baseline, "batch": batch, "lane": lane, "host": host, "build": build,
              "binaries": binaries}
    validate_build(result, baseline, lane)
    return result


def validate_build(record, baseline, lane):
    require(isinstance(record, dict) and record.get("lane") == lane
            and record.get("host") == HOSTS[lane][2], "Wrong editor fixture platform")
    require(all(record.get(k) == baseline[k] for k in ("commit", "tree")), "Wrong editor revision")
    build = record.get("build")
    require(isinstance(build, dict) and isinstance(build.get("commit"), str)
            and re.fullmatch("[a-f0-9]{7,40}", build["commit"])
            and baseline["commit"].startswith(build["commit"])
            and re.fullmatch(build["commit"] + r"-[0-9]{23}", str(build.get("id", "")))
            and re.fullmatch(r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ", str(build.get("built_at", "")))
            and re.sub(r"\D", "", build["built_at"]) == build["id"].split("-")[1][:14],
            "Invalid editor build identity")
    hashes = record.get("binaries")
    require(isinstance(hashes, dict) and hashes.keys() == {"velto-cli", "velto-engine"}
            and all(re.fullmatch("[a-f0-9]{64}", str(v)) for v in hashes.values()),
            "Missing editor binary digests")


def verified_peer(peer, local):
    other = next(lane for lane in HOSTS if lane != local["lane"])
    record = json.loads(sidecar(peer).read_text("utf-8"), object_pairs_hook=unique_object)
    validate_build(record, local, other)
    require(batch_id(record.get("batch")) == batch_id(local["batch"]), "Wrong comparison batch")
    data = peer.read_bytes()
    require(record.get("sha256") == sha256(data).hexdigest(), "Editor archive digest mismatch")
    return data


def emit(path, data, local):
    record = {**local, "sha256": sha256(data).hexdigest()}
    with path.open("xb") as archive:
        archive.write(data)
    try:
        with sidecar(path).open("x", encoding="utf-8") as metadata:
            json.dump(record, metadata, indent=2)
    except OSError:
        path.unlink()
        raise


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--emit", type=Path, help="write the CRLF fixture to a new .veltopack")
    parser.add_argument("--peer", type=Path, help="check a copy produced by --emit on the other OS")
    parser.add_argument("--batch", required=True, help="Unique ID shared by both desktops")
    args = parser.parse_args()
    require(__debug__, "Assertions must be enabled for editor checks")
    for path in (args.emit, args.peer):
        if path and path.suffix.lower() != ".veltopack":
            parser.error("Expected a .veltopack path")
    local = provenance(args.batch)
    peer = verified_peer(args.peer, local) if args.peer else None
    for newline in ("\n", "\r\n"):
        with TemporaryDirectory() as temp:
            output, clip = edit_and_pack(Path(temp).resolve(), newline)
            reopen(output, clip)
            if newline == "\r\n":
                if peer is not None:
                    reopen(output, clip, peer)
                data = output.read_bytes()
    require(revision() == {k: local[k] for k in ("commit", "tree")}, "Checkout changed during run")
    for name, digest in local["binaries"].items():
        require(sha256((BIN / (name + EXE)).read_bytes()).hexdigest() == digest, "Executable changed")
    if args.emit:
        emit(args.emit, data, local)
    print(json.dumps(local, sort_keys=True))
    if peer is None:
        print("Local editor checks only. Cross-platform transfer remains unverified.")
    else:
        print(f"Verified inbound CRLF archive SHA-256 {sha256(peer).hexdigest()}. "
              "Check the reverse direction separately.")


if __name__ == "__main__":
    main()
