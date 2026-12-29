"""Check shared curves across CLI, MCP and trusted scripts in a disposable project."""
import hashlib
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import time

from isolated_session import package_fixture, session, working_source
from transaction_tests import verify_curve_routing


MOD = "midi:keys:1:cc:1"
EXPR = "midi:keys:1:cc:11"
WET = "mock:keys:reverb"
PRESSURE = "midi:keys:1:channel_pressure"
VELOCITY = "track:keys:velocity"
PROJECT = """velto 1 id curve_check
title "Curve exchange"
tempo 120
meter 4/4
bars 3
meter_point six 2 6/8
tempo_point slow 2:3 60 step
track keys "Keys"
  clip a 1:1 phrase repeat 2 // keep both occurrences
end
track spare "Spare"
end
pattern phrase 1
  note 1:2 60 1 80 id root
  note 1:2 64 1 90 id third
end
curve_source motion 4
curve_point motion a 0 0 linear
curve_point motion b 1 1 linear midi 6 before 4 0.25
curve_point motion c 4 0 hold
finish
""".replace("\n", "\r\n")

SCRIPT = """def run(ctx, note=None):
    if note:
        return [ctx.sample_curve("track:keys:velocity", note_id=note).value,
                ctx.sample_curve("midi:keys:1:channel_pressure", beat=5.25, note_id=note).value]
    reading = ctx.sample_curve("midi:keys:1:cc:11", beat=4)
    with ctx.transaction() as tx:
        tx.edit_curves([
            dict(action="detach", id=reading.instance, source="local"),
            dict(action="replace_range", source="local", start=0, end=4, points=[
                dict(id="a", beat=0, value=0.25), dict(id="b", beat=3, value=0.75),
                dict(id="c", beat=4, value=0.25)]),
            dict(action="set_link", id=reading.instance, link=dict(driver="mod", axis="time")),
        ])
    return [reading.source, reading.value]
"""


def manifest(folder):
    script = folder / "probe.py"
    script.write_bytes(SCRIPT.encode())
    actions = []
    for name, grants in [("inspect", ["project.read"]), ("edit", ["project.read", "project.write"])]:
        actions.append(dict(
            id="user." + name, name=name, description="Check shared curve access",
            path=script.name, sha256=hashlib.sha256(script.read_bytes()).hexdigest(),
            permissions=grants, timeout_ms=30000,
            inputSchema={"type": "object", "properties": {"note": {"type": "string"}}}))
    path = folder / "trusted.json"
    path.write_text(json.dumps({"actions": actions}), encoding="utf-8")
    return path


def run_script(cli, name, **arguments):
    job = cli("execute_action", id="user." + name, arguments=arguments)["job"]
    deadline = time.monotonic() + 35
    while True:
        task = cli("get_actions_status", job=job)["tasks"][0]
        if task["state"] != "running":
            return task
        assert time.monotonic() < deadline, task
        time.sleep(0.05)


def quantization(path, cli, mcp):
    before = cli("source")
    points = [dict(id="a", x=5.75, y=12), dict(id="b", x=6.25, y=52),
              dict(id="c", x=6.25, y=68)]
    x = {"grid": {"kind": "regular", "interval": {"kind": "note", "denominator": 4}}}
    y = {"grid": {"kind": "step", "min": 0, "max": 100, "step": 25}}
    for options, expected in [
        ({}, [(5.75, 12), (6.25, 60)]),
        (dict(x=x), [(6, 44)]),
        (dict(y=y), [(5.75, 0), (6.25, 50)]),
        (dict(x=x, y=y), [(6, 50)]),
    ]:
        request = dict(kind="quantize", points=points, merge="average", **options)
        result = cli("preview_curve_transform", transform=request)
        assert result == mcp("preview_curve_transform", transform=request)
        assert [(p["x"], p["y"]) for p in result["points"]] == expected, result
        conflict, = result["conflicts"]
        assert conflict["kept_id"] == "c"
        ids = [p["id"] for p in conflict["candidates"]]
        assert ids == (["a", "b", "c"] if "x" in options else ["b", "c"])
    grid = dict(kind="resample", interval=dict(kind="milliseconds", step=250),
                points=[dict(id="lo", x=3, y=0), dict(id="hi", x=7, y=1)])
    samples = mcp("preview_curve_transform", transform=grid)["points"]
    assert [p["x"] for p in samples] == [3, 3.5, 4, 5, 6, 6.5, 7], samples
    assert cli("source") == before and path.read_bytes() == PROJECT.encode()


def instance(name, target, low, high):
    return dict(action="add_instance", instance=dict(
        id=name, target=target, source="motion", start=2, length=8,
        transform={"id": "map_" + name, "from": low, "to": high}))


def value(client, address, beat):
    return client("sample_curve", address=address, beat=beat)["value"]


def stroke(path, cli, mcp):
    original = path.read_bytes()
    rev = cli("source")["revision"]
    points = [dict(id=f"k{i}", beat=i / 2048, value=i % 2) for i in range(8193)]
    replace = dict(action="replace_range", source="motion", start=0, end=4, points=points)
    batch = dict(revision=rev, edits=[dict(op="edit_curves", changes=[replace])])
    preview = cli("preview_transaction", **batch)
    assert preview["count"] == 1 and path.read_bytes() == original
    saved = mcp("transaction", **batch)
    assert saved["revision"] == rev + 1 and path.read_bytes() == preview["source"].encode()
    assert cli("query", entity="curve_points", filter={"source": "motion"}, limit=1)["total"] == len(points)
    peak = 2 + 8191 / 1024
    assert [value(mcp, target, peak) for target in (MOD, EXPR, WET)] == [110, 100, 10]
    assert cli("transaction", success=False, **batch)["code"] == "conflict"
    cli("undo", revision=saved["revision"])
    assert path.read_bytes() == original


def sharing(path, cli, mcp):
    rev = cli("source")["revision"]
    result = mcp("edit_curves", revision=rev, changes=[
        instance("mod", MOD, 20, 110), instance("expr", EXPR, 45, 125),
        instance("wet", WET, 30, 10)])
    assert value(cli, EXPR, 4) == 125
    cli("edit_curves", revision=result["revision"], changes=[
        {"action": "update_instance", "id": "expr", "from": 20, "to": 100}])
    assert [value(mcp, target, 4) for target in (MOD, EXPR, WET)] == [110, 100, 10]
    stroke(path, cli, mcp)

    before = cli("source")
    assert run_script(cli, "inspect")["code"] == "denied"
    assert mcp("execute_action", id="user.edit", success=False)["code"] == "denied"
    assert cli("source") == before and path.read_bytes() == before["source"].encode()
    task = run_script(cli, "edit")
    assert task["state"] == "completed" and task["result"] == ["motion", 100], task
    linked = mcp("sample_curve", address=EXPR, beat=4)
    assert linked["source"] == "local" and linked["value"] == 80
    assert linked["revision"] == before["revision"] + 1
    undo = mcp("undo", revision=linked["revision"])
    assert path.read_bytes() == before["source"].encode()
    redo = cli("redo", revision=undo["revision"])
    assert value(mcp, EXPR, 4) == 80
    unlinked = mcp("edit_curves", revision=redo["revision"], changes=[
        dict(action="set_link", id="expr", link=None)])
    assert value(cli, EXPR, 8) == 80 and value(cli, EXPR, 4) == 53
    cli("edit_curves", revision=unlinked["revision"], changes=[
        dict(action="set_link", id="expr", link=dict(driver="mod", axis="value"))])
    assert value(mcp, EXPR, 8) == 100 and value(mcp, EXPR, 4) == 47
    assert value(cli, MOD, 4) == 110 and value(cli, WET, 4) == 10


def bind_notes(path, cli, mcp):
    state = cli("get")
    clip = state["document"]["project"]["tracks"][0]["clips"][0]
    notes = {(n["start"], n["midi"]): n["id"] for n in clip["notes"]}
    bound = notes[5, 60]
    invert = dict(id="flip", enabled=True, effect=dict(op="invert"))
    changes = [
        dict(action="set_chain", id="expr", chain=[
            dict(id="twice", enabled=True, effect=dict(op="loop", cycles=2)), invert]),
        instance("accent", VELOCITY, 1, 121),
        dict(action="bind_note", id="accent", note_id=bound),
        dict(action="set_chain", id="accent", chain=[
            invert, dict(id="half", enabled=True, effect=dict(op="strength", factor=0.5))]),
        instance("touch", PRESSURE, 0, 100),
        dict(action="bind_note", id="touch", note_id=bound),
    ]
    saved = mcp("edit_curves", revision=state["revision"], changes=changes)
    assert [value(cli, EXPR, beat) for beat in (2, 5, 6, 9, 10)] == [100, 20, 100, 20, 100]
    assert value(mcp, PRESSURE, 5.25) is None
    for key, expected in [((1, 60), 80), ((5, 64), 90), ((5, 60), 61)]:
        sample = cli("sample_curve", address=VELOCITY, note_id=notes[key])
        assert sample["value"] == expected and sample["beat"] == key[0], sample
    assert run_script(cli, "inspect", note=bound)["result"] == [61, 100]
    assert run_script(cli, "inspect", note=notes[5, 64])["result"] == [90, None]
    before = path.read_bytes()
    edit = dict(track="keys", clip=clip["uid"], note_id=bound, revision=saved["revision"])
    assert cli("edit_note", action="delete", success=False, **edit)["code"] == "invalid"
    assert path.read_bytes() == before
    moved = cli("edit_note", action="update", start=5.5, length=0.5, **edit)
    sample = mcp("sample_curve", address=PRESSURE, note_id=bound, beat=5.625)
    assert sample["instance"] == "touch" and sample["value"] == 100
    undo = mcp("undo", revision=moved["revision"])
    assert path.read_bytes() == before
    cli("redo", revision=undo["revision"])
    return bound


def midi_round_trip(path, cli, mcp, bound):
    original = path.read_bytes()
    state = mcp("get")
    assert not state["status"]["can_undo"] and not state["status"]["can_redo"]
    sample = cli("sample_curve", address=VELOCITY, note_id=bound)
    assert (sample["beat"], sample["seconds"], sample["value"]) == (5.5, 2.375, 61)
    assert mcp("sample_curve", address=PRESSURE, note_id=bound, beat=5.625)["value"] == 100
    assert mcp("sample_curve", address=EXPR, beat=7)["seconds"] == 3
    assert [value(cli, EXPR, beat) for beat in (5, 6)] == [20, 100]
    midi = "exchange.mid"
    cli("export_midi", path=midi)
    assert path.read_bytes() == original
    added = mcp("import_midi_controls", revision=state["revision"], path=midi, track="spare",
                from_beat=4, beat=0, channel=1)
    assert value(cli, "midi:spare:1:cc:1", 0) == 110
    assert value(cli, "midi:spare:1:cc:11", 1) == 100
    restored = cli("undo", revision=added["revision"])
    assert path.read_bytes() == original
    imported = mcp("import_midi", revision=restored["revision"], path=midi)
    project = cli("get")["document"]["project"]
    track, = project["tracks"]
    notes = {(n["start"], n["midi"]): n["velocity"] for n in track["clips"][0]["notes"]}
    assert notes == {(1, 60): 80, (1, 64): 90, (5, 64): 90, (5.5, 60): 61}, notes
    targets = {i["target"] for i in project["curves"]["instances"]}
    assert targets == {"midi:t0:1:cc:1", "midi:t0:1:cc:11"}, targets
    assert all(p["curve"] == "hold" for s in project["curves"]["sources"] for p in s["points"])
    # The shared value link, loop and inversion must also transform the earlier CC11 message.
    expression = next(i for i in project["curves"]["instances"] if i["target"].endswith(":cc:11"))
    source = next(s for s in project["curves"]["sources"] if s["id"] == expression["source"])
    repeats = []
    for point in source["points"]:
        sequence = point["midi"]
        if "before" in sequence:
            (order, earlier), = sequence["before"]
            assert order < sequence["order"]
            repeats.append((expression["start"] + point["beat"], round(earlier * 127)))
    assert repeats == [(5, 80), (9, 80)], repeats
    for beat, expected in [(5, 20), (6, 100), (9, 20), (10, 100)]:
        assert value(mcp, "midi:t0:1:cc:11", beat) == expected
    assert cli("sample_curve", address="midi:t0:1:cc:11", beat=7)["seconds"] == 3
    cli("undo", revision=imported["revision"])
    assert path.read_bytes() == original
    assert mcp("get")["document"]["project"] == state["document"]["project"]


def main(folder):
    package = package_fixture(folder / "curves.veltopack", PROJECT.encode())
    path = working_source(package)
    with session(package, actions=manifest(folder)) as (_, cli, mcp):
        state = cli("get")
        assert package.samefile(state["document"]["file"]) and not state["document"]["error"], state
        verify_curve_routing(path, cli, mcp)
        quantization(path, cli, mcp)
        print("PASS: shared SVG, independent X/Y grids, collisions and time conversion")
        sharing(path, cli, mcp)
        print("PASS: stroke, ranges, permission checks, linked axes and script undo")
        bound = bind_notes(path, cli, mcp)
        saved = path.read_bytes()
        cli("save_package", revision=cli("source")["revision"])
    with session(package) as (_, cli, mcp):
        assert path.read_bytes() == saved
        midi_round_trip(path, cli, mcp, bound)
        print("PASS: chains, note occurrences, reopen, MIDI files and exact undo")


if __name__ == "__main__":
    with TemporaryDirectory() as root:
        main(Path(root))
