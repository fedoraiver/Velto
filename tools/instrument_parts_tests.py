"""Verify shared instrument parts offline using prebuilt CLI and engine binaries."""

import hashlib
import json
from pathlib import Path
import platform
import sys
import tempfile
import time

from isolated_session import package_fixture, session, working_source
from plugin_tests import fixtures


INSTANCE = "rack"
CLASS_ID = "0123456789ABCDEF0123456789ABCDEF"
PLUGIN_ID = f"vst3_{CLASS_ID}"
SOURCE = """velto 1
title "Shared instrument acceptance"
tempo 120
meter 4/4
bars 2
track keys "Keys"
    insert synth 0 // shared device slot
    send room post ambience -9 // independent send
end
track bass "Bass"
    clip low 1:1 bass_notes
end
track lead "Lead"
    clip high 1:1 lead_notes
end
track ambience "Ambience"
end
pattern bass_notes 1
    note 1:1 36 1 80 id bass_note
end
pattern lead_notes 1
    note 1:1 72 1 90 id lead_note
end
"""
PARTS = [
    dict(id="main", instance=INSTANCE, track="keys", name="Keys // Main",
         midi_channel=1, output=1),
    dict(id="low", instance=INSTANCE, track="bass", name="Bass",
         midi_channel=2, output=2, mixer_insert=8),
    dict(id="high", instance=INSTANCE, track="lead", name="Lead",
         midi_channel=16, output=16),
]
ROOM = dict(id="room", tap="post", target="ambience", gain_db=-9)


def make_project(root):
    # Package the header-only fixture with metadata so it can match a class statically.
    vst3_dir = root / "VST [offline]"
    bundle = vst3_dir / "Shared.vst3"
    binary_dir = bundle / "Contents" / "x86_64-win"
    binary_dir.mkdir(parents=True)
    headers = root / "headers"
    fixtures(headers)
    header = (headers / "Test.vst3").read_bytes()
    (binary_dir / bundle.name).write_bytes(header)
    fingerprint = hashlib.sha256(header).hexdigest()
    metadata = {"Classes": [{"CID": CLASS_ID, "Name": "Shared fixture",
                             "Category": "Audio Module Class"}]}
    (bundle / "Contents" / "moduleinfo.json").write_text(json.dumps(metadata), encoding="utf-8")

    blobs = {}
    references = []
    for data in (b"offline component state", b"offline controller state"):
        digest = hashlib.sha256(data).hexdigest()
        blobs[f".velto-resources/{digest}.blob"] = data
        references.append(f"sha256:{len(data)}:{digest}")
    declarations = (
        f"plugin_device {INSTANCE} keys synth vst3 {CLASS_ID} {fingerprint} on\n"
        f"plugin_state {INSTANCE} {PLUGIN_ID} 1 {' '.join(references)} // shared state\n"
    )
    source = (SOURCE + declarations + "finish\n").replace("\n", "\r\n").encode()
    project = package_fixture(root / "parts.veltopack", source, members=blobs)
    return project, bundle, fingerprint, blobs, declarations.replace("\n", "\r\n")


def discover(bundle, fingerprint, cli, mcp):
    tools = {tool["name"]: tool for tool in cli("describe")["tools"]}
    schema = tools["set_instrument_parts"]["inputSchema"]
    assert set(schema["required"]) == {"revision", "instance", "parts"}, schema
    assert "preview_transaction" in tools
    # The isolated session has already compared describe with MCP tools/list.
    mcp("discover_plugins")
    deadline = time.monotonic() + 15
    while (catalog := cli("list_plugins"))["busy"]:
        if time.monotonic() >= deadline:
            raise TimeoutError("Static VST3 discovery did not finish")
        time.sleep(0.05)
    assert mcp("list_plugins") == catalog
    assert catalog["discovered"] and catalog["error"] is None, catalog
    module, = catalog["modules"]
    assert Path(module["path"]).samefile(bundle), module
    assert (module["format"], module["source"], module["fingerprint"], module["error"]) == (
        "vst3", "module_info", fingerprint, None
    ), module
    processor, = module["classes"]
    assert (processor["cid"], processor["plugin_id"]) == (CLASS_ID, PLUGIN_ID), processor


def read_project(path, call):
    snapshot = call("get")
    document = snapshot["document"]
    assert document["error"] is None, document["error"]
    assert path.read_bytes() == document["source"].encode("utf-8")
    status = snapshot["status"]
    assert not status["playing"] and not status["exports"] and status["export"] is None, status
    assert status["devices"]["input"] is None and status["devices"]["output"] is None, status
    return dict(revision=snapshot["revision"], document=document, status=status)


def check_layout(project, parts):
    assert project.get("instrument_parts", []) == parts, project.get("instrument_parts")
    tracks = {track["id"]: track for track in project["tracks"]}
    sends = {send["id"]: send for send in tracks["keys"]["sends"]}
    expected = {"room": ROOM}
    for part in parts:
        if part["output"] > 1:
            send_id = f"part_{part['id']}"
            expected[send_id] = dict(id=send_id, tap=f"synth:{part['output'] - 1}",
                                     target=part["track"], gain_db=0)
    assert sends == expected, sends
    assert all(not tracks[track].get("sends") for track in ("bass", "lead", "ambience"))


def check_shared_device(call, parts, fingerprint, status):
    listing = call("list_plugin_devices")
    assert listing["parts"] == parts and not listing["unplaced"] and not listing["editors"], listing
    device, = listing["devices"]
    expected = dict(instance_id=INSTANCE, track="keys", slot="synth", position=0, format="vst3",
                    class_id=CLASS_ID, fingerprint=fingerprint, plugin_id=PLUGIN_ID,
                    state_version=1, status=status, bound=False, bypassed=False,
                    load_authorized=False, gui_authorized=False)
    assert {key: device[key] for key in expected} == expected, device
    assert device["preset"] and device["preset_version"], device
    hosts = call("list_plugin_hosts")
    assert not hosts["busy"] and not hosts["hosts"] and not hosts["failed"], hosts
    return device


def check_rejections(path, cli, mcp, shared, stale_revision):
    op = "set_instrument_parts"
    revision = shared["revision"]
    rejected = cli(op, success=False, revision=stale_revision, instance=INSTANCE, parts=[])
    assert rejected["code"] == "conflict", rejected
    assert read_project(path, mcp) == shared

    main, low, high = PARTS
    invalid_parts = [
        [low, high],  # Missing the owner on output 1.
        [main, dict(low, output=0), high],
        [main, low, dict(high, output=17)],
        [main, low, dict(high, output=low["output"])],
        [main, low, dict(high, midi_channel=low["midi_channel"])],
        [main, low, dict(high, midi_channel=17)],
        [main, low, dict(high, id=low["id"])],
        [main, low, dict(high, track=low["track"])],
        [main, low, dict(high, track="missing")],
        [main, low, dict(high, instance="other")],
        [main, dict(low, mixer_insert=501), high],
    ]
    for parts in invalid_parts:
        rejected = mcp(op, success=False, revision=revision, instance=INSTANCE, parts=parts)
        assert rejected["code"] == "invalid", (parts, rejected)
        assert read_project(path, cli) == shared

    rejected = cli("edit_routing", success=False, revision=revision, track="keys", kind="send",
                   action="delete", id="part_high")
    assert rejected["code"] == "invalid", rejected
    assert read_project(path, mcp) == shared

    reassigned = [main, dict(low, output=16), dict(high, output=2)]
    prefix = [dict(op=op, instance=INSTANCE, parts=reassigned),
              dict(op="set_track", track="lead", pan=0.5)]
    preview = mcp("preview_transaction", revision=revision, edits=prefix)
    assert preview["changed"] and preview["count"] == len(prefix)
    check_layout(preview["project"], reassigned)
    lead, = (track for track in preview["project"]["tracks"] if track["id"] == "lead")
    assert lead["pan"] == 0.5, lead
    assert read_project(path, cli) == shared
    edits = [*prefix, dict(op=op, instance=INSTANCE, parts=[main, low, dict(high, output=17)])]
    for call, batch in ((cli, "preview_transaction"), (mcp, "transaction")):
        rejected = call(batch, success=False, revision=revision, edits=edits)
        assert rejected["code"] == "invalid", rejected
        assert read_project(path, cli) == shared


def note(project, track):
    row, = (item for item in project["tracks"] if item["id"] == track)
    clip, = row["clips"]
    result, = clip["notes"]
    return clip["uid"], result


def edit_notes(path, cli, mcp, shared):
    snapshots = [shared]
    for call, track, other, midi in ((cli, "bass", "lead", 43), (mcp, "lead", "bass", 76)):
        previous = snapshots[-1]
        project = previous["document"]["project"]
        uid, before = note(project, track)
        edit = call("edit_note", revision=previous["revision"], track=track, clip=uid,
                    action="update", scope="pattern", note_id=before["source_id"], midi=midi)
        assert edit["revision"] == previous["revision"] + 1, edit
        current = read_project(path, call)
        modified = current["document"]["project"]
        assert note(modified, track) == (uid, dict(before, midi=midi))
        assert note(modified, other) == note(project, other)
        check_layout(modified, PARTS)
        snapshots.append(current)
    return snapshots[1:]


def check_history(path, cli, mcp, snapshots):
    revision = snapshots[-1]["revision"]
    for op, targets in (("undo", reversed(snapshots[:-1])), ("redo", snapshots[1:])):
        for index, target in enumerate(targets):
            call = (cli, mcp)[index % 2]
            result = call(op, revision=revision)
            assert result["revision"] == revision + 1, result
            revision = result["revision"]
            current = read_project(path, call)
            assert current["document"] == dict(target["document"], revision=revision)
            status = current["status"]
            assert status["can_undo"] == (op == "redo" or index < len(snapshots) - 2), status
            assert status["can_redo"] == (op == "undo" or index < len(snapshots) - 2), status


def expected_fl_parts(instance):
    return [
        dict(id="keys", instance=instance, track="keys", name="Keys",
             midi_channel=1, output=1, mixer_insert=1),
        dict(id="bass", instance=instance, track="bass", name="Bass",
             midi_channel=2, output=2, mixer_insert=2),
        dict(id="lead", instance=instance, track="lead", name="Lead",
             midi_channel=3, output=3, mixer_insert=3),
    ]


def verify_example(root):
    example = Path(__file__).resolve().parents[1] / "examples" / "FL-Studio.veltopack"
    path = root / "layout.veltopack"
    contents = example.read_bytes()
    with path.open("xb") as copy:
        copy.write(contents)
    with session(path) as (_, cli, mcp):
        assert not cli("get")["document"]["error"]
        devices = cli("list_plugin_devices")
        parts = devices["parts"]
        assert parts == expected_fl_parts("fl_placeholder"), parts
        device, = devices["devices"]
        assert device["instance_id"] == "fl_placeholder", device
        assert device["bypassed"] and not device["load_authorized"]
        assert not cli("list_plugin_hosts")["hosts"]
        hosts = mcp("list_capabilities")["plugin_hosts"]
        vst3 = hosts["formats"]["vst3"]
        assert (vst3["auxiliary_inputs"], vst3["auxiliary_outputs"]) == (3, 15)
        for layout in [hosts["formats"]["vst2"], hosts["routing"]]:
            assert (layout["auxiliary_inputs"], layout["auxiliary_outputs"]) == (7, 16)

        cleared = cli("set_instrument_parts", revision=devices["revision"],
                      instance=device["instance_id"], parts=[])
        assert mcp("list_plugin_devices")["parts"] == []
        # Use a synthetic VST2 identity to exercise replacement without loading a plug-in.
        target = "fl_synth"
        identity = dict(format="vst2", class_id="F1030001", fingerprint="ab" * 32)
        replaced = cli("edit_plugin_device", revision=cleared["revision"], action="replace",
                       instance=device["instance_id"], new_instance=target, **identity)
        assert replaced["instance_id"] == target, replaced
        mapped = [dict(part, instance=target) for part in parts]
        saved = mcp("set_instrument_parts", revision=replaced["revision"],
                    instance=target, parts=mapped)
        listing = cli("list_plugin_devices")
        assert listing["revision"] == saved["revision"], listing
        assert listing["parts"] == expected_fl_parts(target), listing
        placed, = listing["devices"]
        expected = dict(instance_id=target, track="keys", slot="wrapper", position=0,
                        bypassed=False, load_authorized=False, **identity)
        assert {key: placed[key] for key in expected} == expected, placed
        project = mcp("get")["document"]["project"]
        assert project["instrument_parts"] == expected_fl_parts(target), project
        owner, = (track for track in project["tracks"] if track["id"] == "keys")
        assert owner["sends"] == [
            dict(id="part_bass", tap="wrapper:1", target="bass", gain_db=0),
            dict(id="part_lead", tap="wrapper:2", target="lead", gain_db=0),
        ], owner
        assert not cli("list_plugin_hosts")["hosts"]
    assert path.read_bytes() == contents
    print("PASS: silent FL Studio example, directional buses and part transfer to a replacement")


def verify(root):
    package, bundle, fingerprint, blobs, declarations = make_project(root)
    path = working_source(package)
    with session(package, vst3_dirs=[bundle.parent]) as (_, cli, mcp):
        baseline = read_project(path, cli)
        discover(bundle, fingerprint, cli, mcp)
        assert read_project(path, mcp) == baseline
        device = check_shared_device(cli, [], fingerprint, "unauthorized")
        revision = baseline["revision"]
        mapping = dict(instance=INSTANCE, parts=PARTS)
        edits = [dict(op="set_instrument_parts", **mapping)]
        preview = cli("preview_transaction", revision=revision, edits=edits)
        assert preview == mcp("preview_transaction", revision=revision, edits=edits)
        assert (preview["revision"], preview["count"]) == (revision, 1), preview
        assert preview["preview"] and preview["changed"], preview
        check_layout(preview["project"], PARTS)
        assert read_project(path, cli) == baseline

        saved = mcp("set_instrument_parts", revision=revision, **mapping)
        assert saved["revision"] == revision + 1, saved
        shared = read_project(path, cli)
        assert shared["document"]["source"] == preview["source"]
        assert shared["document"]["project"] == preview["project"]
        assert check_shared_device(mcp, PARTS, fingerprint, "unauthorized") == device
        check_rejections(path, cli, mcp, shared, revision)
        snapshots = [baseline, shared, *edit_notes(path, cli, mcp, shared)]
        check_history(path, cli, mcp, snapshots)
        assert check_shared_device(cli, PARTS, fingerprint, "unauthorized") == device
        saved_source = path.read_bytes()
        cli("save_package", revision=cli("source")["revision"])
    print("PASS: CLI and MCP preserve output 16 and reject output 17 without publishing edits")
    print("PASS: separate MIDI edits and the instrument mapping each undo and redo in one step")

    with session(package) as (_, cli, mcp):
        reopened = read_project(path, mcp)
        assert path.read_bytes() == saved_source
        assert not reopened["status"]["can_undo"] and not reopened["status"]["can_redo"]
        project = reopened["document"]["project"]
        assert project["tracks"] == snapshots[-1]["document"]["project"]["tracks"]
        check_layout(project, PARTS)
        device = dict(device, status="unknown")
        assert check_shared_device(mcp, PARTS, fingerprint, "unknown") == device

        revision = reopened["revision"]
        for call, parts in ((cli, PARTS[:2]), (mcp, [])):
            result = call("set_instrument_parts", revision=revision, instance=INSTANCE, parts=parts)
            assert result["revision"] == revision + 1, result
            revision = result["revision"]
            current = read_project(path, call)["document"]
            check_layout(current["project"], parts)
            assert check_shared_device(call, parts, fingerprint, "unknown") == device
            assert declarations in current["source"]
            assert "    send room post ambience -9 // independent send\r\n" in current["source"]
            assert "\n" not in current["source"].replace("\r\n", "")
            for track in ("bass", "lead"):
                assert note(current["project"], track) == note(project, track)
            for blob, content in blobs.items():
                assert (path.parent / blob).read_bytes() == content, blob
    print("PASS: reopening and detaching parts preserve offline state and independent routing")


if __name__ == "__main__":
    if sys.platform != "win32" or platform.machine().lower() not in ("amd64", "x86_64"):
        raise SystemExit("This check requires Windows x64.")
    with tempfile.TemporaryDirectory(prefix="Velto instrument parts ") as directory:
        verify_example(Path(directory).resolve())
        verify(Path(directory).resolve())
