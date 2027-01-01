"""Cross-client media edits on a disposable project with inert placeholder bytes."""

import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from isolated_session import (ROOT, package_fixture, package_members, run_case, session,
                              test_programs, working_source)


EXAMPLES = ROOT / "examples" / "javascript"
PLACEHOLDER = b"\x00\xff\r\nVelto fixture\x00"
CLIP = "lead:take"
WORKER = b'''def run(ctx, check=False):
    if check:
        ctx.actions.invoke("velto.check_media", id="voice")
        return
    uid = "lead:take"
    start = ctx.convert_time(clip=uid, local_seconds=0)
    middle = ctx.convert_time(clip=uid, beat=4)
    with ctx.transaction("Align midpoint") as tx:
        tx.edit_clip("lead", "update", clip=uid, stretch_ratio=1.5, pitch_semitones=-3)
        tx.edit_clip("lead", "update", clip=uid, warp_edit={
            "action": "add", "id": "midpoint", "beat": 5,
            "source_seconds": middle.source_seconds - start.source_seconds,
        })
    return middle.source_frame
'''


def install_actions(directory):
    (directory / "align.py").write_bytes(WORKER)
    actions = []
    for name, grants in [("align", ["project.write"]), ("readonly", ["actions.invoke"])]:
        actions.append({
            "id": "user." + name, "name": name, "description": "Align a source landmark",
            "path": "align.py", "sha256": hashlib.sha256(WORKER).hexdigest(),
            "permissions": ["project.read", *grants], "expose_to_mcp": name == "align",
            "inputSchema": {"type": "object", "properties": {"check": {"type": "boolean"}}},
        })
    manifest = directory / "trusted.json"
    manifest.write_text(json.dumps({"actions": actions}), encoding="utf-8")
    return manifest


def action(call, name, *, denied=False, **options):
    job = call("execute_action", id="user." + name, **options)["job"]
    deadline = time.monotonic() + 15
    while True:
        task, = call("get_actions_status", job=job)["tasks"]
        if task["state"] != "running":
            assert task["state"] == ("failed" if denied else "completed"), task
            if denied:
                assert task["code"] == "denied", task
            return task
        assert time.monotonic() < deadline, task
        time.sleep(0.05)


def example(port, mode, cli, mcp):
    run = subprocess.run(["node", EXAMPLES / "media.mjs", port, mode], check=True,
                         stdout=subprocess.PIPE, encoding="utf-8", timeout=20)
    plan = json.loads(run.stdout)
    clips = plan.pop("clips")
    preview = cli("preview_transaction", **plan)
    assert preview == mcp("preview_transaction", **plan)
    assert clips == [c for track in preview["project"]["tracks"] for c in track["clips"] if c.get("media")]
    assert preview["changed"] and preview["revision"] == plan["revision"]
    return plan, preview


def verify_capabilities(call):
    # Native clip processing is available even while the source is offline.
    sources = call("query", entity="media")["items"]
    assert [(item["id"], item["prepared"]) for item in sources] == [("voice", False)]
    clips = call("query", entity="clips")["items"]
    needs = {item["uid"]: item["unsupported_processing"] for item in clips}
    assert needs == {CLIP: [], "double:take": [], "lead:guide": None}, needs


def verify_warp(package, port, cli, mcp, placeholder):
    project = working_source(package)
    before = project.read_bytes()
    plan, preview = example(port, "warp", cli, mcp)
    revision = plan["revision"]
    verify_capabilities(mcp)
    # A same-named external file cannot replace the exact package media path.
    denied = cli("prepare_media", id="voice", revision=revision, action="load",
                 path=str(package.parent / placeholder.name), success=False)
    assert denied["code"] == "invalid", denied
    verify_capabilities(cli)
    assert mcp("describe_action", id="velto.edit_clip")["permissions"] == ["project.write"]
    assert mcp("execute_action", id="user.readonly", success=False)["code"] == "denied"
    action(cli, "readonly", denied=True)
    action(cli, "readonly", denied=True, preview=True)
    action(cli, "readonly", denied=True, arguments={"check": True})
    worker = action(mcp, "align", revision=revision, preview=True)
    assert worker["result"] == 144000
    assert (worker["base_revision"], worker["edits"]) == (revision, plan["edits"])
    assert project.read_bytes() == before and not cli("get")["status"]["can_undo"]

    # Endpoints can be queried, but cannot be inserted as interior anchors.
    for frame in (48000, 240000):
        point = dict(action="add", id="edge", beat=2, source_frame=frame)
        invalid = [*plan["edits"], dict(op="edit_clip", track="lead", clip=CLIP,
                                       action="update", warp_edit=point)]
        for call, op in [(cli, "preview_transaction"), (mcp, "transaction")]:
            assert call(op, revision=revision, edits=invalid, success=False)["code"] == "invalid"
    assert project.read_bytes() == before and cli("get")["revision"] == revision
    saved = action(cli, "align", revision=revision)
    assert saved["revision"] == revision + 1
    verify_capabilities(mcp)
    assert cli("get_parameter", address=f"clip:{CLIP}:pitch_semitones")["value"] == -3
    assert cli("get_parameter", address=f"clip:{CLIP}:stretch_ratio")["value"] == 1.5
    assert project.read_bytes() == preview["source"].encode()
    assert placeholder.read_bytes() == PLACEHOLDER
    assert mcp("transaction", **plan, success=False)["code"] == "conflict"
    assert cli("execute_action", id="user.align", revision=revision, success=False)["code"] == "conflict"
    document = mcp("get")["document"]
    assert document["project"] == preview["project"]
    assert package.samefile(document["file"])

    # TypeScript verifies both directions and commits a reversed placement.
    subprocess.run(["node", "--experimental-strip-types", ROOT / "tools/velto-js/media.mts",
                    port, document["file"]], check=True, timeout=25)
    reverse = mcp("convert_time", clip=CLIP, source_frame=192000)
    assert placeholder.read_bytes() == PLACEHOLDER
    assert reverse["beat"] == 4 and reverse["revision"] == saved["revision"] + 1
    assert reverse == cli("execute_action", id="velto.convert_time", revision=reverse["revision"],
                          arguments={"clip": CLIP, "source_frame": 192000})
    assert cli("get_parameter", address="clip:lead:take:warp")["value"] == [
        {"id": "midpoint", "seconds": 2, "source_seconds": 1}]
    undone = cli("undo", revision=reverse["revision"])
    assert project.read_bytes() == preview["source"].encode()
    assert not mcp("undo", revision=undone["revision"])["status"]["can_undo"]
    verify_capabilities(cli)
    assert project.read_bytes() == before
    print("PASS: Python Action permissions, JS warp, TypeScript frame mapping, conflicts and undo")


def verify(directory, gui):
    members = package_members(ROOT / "examples/Media.veltopack")
    original = members.pop("project.velto").replace(
        b'"Media/voice.wav" 12', b'"Media/voice.wav" frames 576000 48000')
    assert b'"Media/voice.wav" frames 576000 48000' in original
    members["Media/voice.wav"] = PLACEHOLDER
    package = package_fixture(directory / "copy.veltopack", original, members=members)
    project = working_source(package)
    placeholder = project.parent / "Media/voice.wav"
    external = directory / "voice.wav"
    external.write_bytes(PLACEHOLDER)
    with session(package, actions=install_actions(directory)) as (port, cli, mcp):
        assert package.samefile(cli("get")["document"]["file"])
        for mode, commit, read in [("trim-fade", mcp, cli), ("split-gain", cli, mcp)]:
            plan, preview = example(port, mode, cli, mcp)
            assert project.read_bytes() == original
            saved = commit("transaction", **plan)
            assert saved["revision"] == plan["revision"] + 1
            assert read("get")["document"]["project"] == preview["project"]
            assert project.read_bytes() == preview["source"].encode()
            assert placeholder.read_bytes() == PLACEHOLDER
            assert not read("undo", revision=saved["revision"])["status"]["can_undo"]
            assert project.read_bytes() == original
            print(f"PASS: {mode} example, CLI and MCP preview, commit and undo")
        verify_warp(package, port, cli, mcp, placeholder)
        assert placeholder.read_bytes() == PLACEHOLDER
        if gui:
            document = cli("get")["document"]
            assert package.samefile(document["file"])
            revision = document["revision"]
            edits = [dict(op="edit_clip", track=track, clip=track + ":take", action="update",
                          fade_in_shape="equal_power", fade_in_seconds=0.125)
                     for track in ("lead", "double")]
            preview = mcp("preview_transaction", revision=revision, edits=edits)
            run_case("velto-ui", "media::tests::live_inspector_fade_preview_and_commit", "--ignored",
                     programs=test_programs(("velto-ui",)),
                     env={**os.environ, "VELTO_MEDIA_PORT": port, "VELTO_MEDIA_PROJECT": document["file"]})
            assert project.read_bytes() == preview["source"].encode()
            assert placeholder.read_bytes() == PLACEHOLDER
            assert not cli("undo", revision=revision + 1)["status"]["can_undo"]
            assert project.read_bytes() == original
            print("PASS: egui Inspector preview, apply, MCP parity and CLI undo")
    assert external.read_bytes() == PLACEHOLDER
    assert package_members(package)["Media/voice.wav"] == PLACEHOLDER


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temp:
        verify(Path(temp).resolve(), "--gui" in sys.argv)
