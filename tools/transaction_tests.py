"""CLI/MCP integration checks for stable note IDs and atomic edits on the E2E project."""


_REPEATED = """velto 1
title "Edit scope"
tempo 120
meter 4/4
bars 2
track keys "Keys"
  clip a 1:1 voice repeat 2 transpose 12 // two occurrences
  clip b 1:1 voice
end
pattern voice 1
  note 1:1 60 1 80 id tone // source event
end
finish
""".replace("\n", "\r\n")


def verify_transactions(path, cli, mcp):
    """Run before switching projects, and undo the fixture itself before returning."""
    original = cli("get")
    original_bytes = path.read_bytes()
    assert original["document"]["source"].encode() == original_bytes
    cli("apply", revision=original["revision"], source=_REPEATED)
    initial = mcp("get")["document"]
    rev = initial["revision"]
    a, b = initial["project"]["tracks"][0]["clips"]
    one, two = a["notes"]
    other = b["notes"][0]
    assert len({one["id"], two["id"], other["id"]}) == 3
    assert one["source_id"] == two["source_id"] == other["source_id"]
    selection = mcp("select", track="keys", clip=a["uid"])
    assert selection["status"]["clip"] == a["id"]

    update = dict(op="edit_note", track="keys", clip=a["uid"], action="update")
    edits = [
        dict(update, note_id=two["id"], velocity=123, start=0.5),
        dict(update, note_id=one["id"], start=1.5),
        dict(op="set_tempo", tempo=132),
        dict(op="set_track", track="keys", pan=0.25),
    ]
    preview = cli("preview_transaction", revision=rev, edits=edits)
    assert preview == mcp("preview_transaction", revision=rev, edits=edits)
    assert preview["revision"] == rev and preview["preview"] and preview["changed"]
    assert preview["count"] == len(edits)
    edited, unaffected = preview["project"]["tracks"][0]["clips"]
    assert [n["id"] for n in edited["notes"]] == [two["id"], one["id"]]
    assert [n["velocity"] for n in edited["notes"]] == [123, 80]
    assert edited["pattern"] != a["pattern"] and unaffected["pattern"] == b["pattern"]
    assert unaffected["notes"] == [other]
    assert preview["project"]["tempo"] == 132
    assert preview["project"]["tracks"][0]["pan"] == 0.25
    assert cli("get")["document"] == initial and path.read_bytes() == _REPEATED.encode()

    # A late failure must not publish the earlier stages, including the proposed detachment.
    bad = [*edits, dict(update, note_id="missing", velocity=1)]
    for op in ("preview_transaction", "transaction"):
        assert mcp(op, success=False, revision=rev, edits=bad)["code"] == "invalid"
        assert cli("get")["document"] == initial and path.read_bytes() == _REPEATED.encode()
    committed = mcp("transaction", revision=rev, edits=edits)
    assert committed["revision"] == rev + 1 and not committed["preview"]
    assert cli("get")["document"]["project"] == preview["project"]
    assert path.read_bytes() == preview["source"].encode()
    for op in ("preview_transaction", "transaction"):
        assert cli(op, success=False, revision=rev, edits=edits)["code"] == "conflict"
    undone = cli("undo", revision=committed["revision"])
    assert mcp("get")["document"]["project"] == initial["project"]
    assert path.read_bytes() == _REPEATED.encode()
    redone = mcp("redo", revision=undone["revision"])
    assert path.read_bytes() == preview["source"].encode()
    restored = cli("undo", revision=redone["revision"])

    shared = [dict(update, scope="pattern", note_id=two["source_id"],
                   midi=63, start=0.25, velocity=99)]
    proposed = mcp("preview_transaction", revision=restored["revision"], edits=shared)
    result = cli("transaction", revision=restored["revision"], edits=shared)
    project = mcp("get")["document"]["project"]
    assert project == proposed["project"]
    left, right = project["tracks"][0]["clips"]
    assert left["pattern"] == right["pattern"] == a["pattern"]
    assert [n["start"] for n in left["notes"]] == [0.25, 4.25]
    assert [n["midi"] for n in left["notes"]] == [75, 75]
    assert right["notes"][0]["midi"] == 63
    for old, new in zip((one, two, other), (*left["notes"], *right["notes"]), strict=True):
        assert new["id"] == old["id"] and new["source_id"] == old["source_id"]
        assert new["velocity"] == 99
    reverted = mcp("undo", revision=result["revision"])
    assert path.read_bytes() == _REPEATED.encode()
    revision = verify_note_clipboard(path, cli, mcp, reverted["revision"], a, b)
    cli("undo", revision=revision)
    assert path.read_bytes() == original_bytes
    assert mcp("get")["document"]["project"] == original["document"]["project"]
    status = original["status"]
    if status["track"] is not None:
        cli("select", track=status["track"], clip=status["clip"])


def verify_note_clipboard(path, cli, mcp, revision, source, target):
    """Exchange notes between clients without sharing a system clipboard."""
    original = path.read_bytes()
    selected = dict(track="keys", clip=source["uid"], note_ids=[source["notes"][1]["id"]])
    data = cli("execute_action", id="note.copy", revision=revision, selection=selected)
    note = dict(offset=0, length=1, midi=72, velocity=80)
    assert data == dict(revision=revision, clipboard=dict(version=1, notes=[note]))
    cut = mcp("execute_action", id="note.cut", revision=revision, selection=selected)
    assert cut["clipboard"] == data["clipboard"] and cut["revision"] == revision + 1
    after_cut = path.read_bytes()
    assert after_cut != original

    paste = dict(id="note.paste", selection=dict(track="keys", clip=target["uid"]))
    args = dict(clipboard=cut["clipboard"], beat=1.5)
    assert cli("execute_action", success=False, revision=revision,
               arguments=args, **paste)["code"] == "conflict"
    too_long = dict(version=1, notes=[note, dict(note, offset=2)])
    assert mcp("execute_action", success=False, revision=cut["revision"], **paste,
               arguments=dict(args, clipboard=too_long))["code"] == "invalid"
    assert path.read_bytes() == after_cut

    result = cli("execute_action", revision=cut["revision"], arguments=args, **paste)
    left, right = mcp("get")["document"]["project"]["tracks"][0]["clips"]
    assert len(left["notes"]) == 1 and len(right["notes"]) == 2
    added = right["notes"][1]
    assert (added["start"], added["midi"], added["velocity"]) == (1.5, 72, 80)
    undone = mcp("undo", revision=result["revision"])
    assert path.read_bytes() == after_cut
    restored = cli("undo", revision=undone["revision"])
    assert path.read_bytes() == original
    return restored["revision"]


def verify_curve_routing(path, cli, mcp):
    """One atomic cross-client gesture over a shared shape and a mixer send."""
    original = path.read_bytes()
    rev = cli("get")["revision"]
    changes = [dict(action="add_source", source=dict(
        id="rise", length=2, points=[dict(id="lo", beat=0, value=0),
                                     dict(id="hi", beat=2, value=1)]))]
    mappings = [
        ("mod", "midi:keys:1:cc:1", 20, 110),
        ("expression", "midi:keys:1:cc:11", 45, 125),
        ("wet", "mock:keys:reverb", 30, 10),
        ("level", "track:keys:gain", -18, 0),
    ]
    for name, address, low, high in mappings:
        changes.append(dict(action="add_instance", instance=dict(
            id=name, source="rise", start=0, length=4, target=address,
            transform={"id": "map_" + name, "from": low, "to": high})))
    group = dict(op="edit_track", action="add", name="Return")
    tracks = cli("preview_transaction", revision=rev, edits=[group])["project"]["tracks"]
    target = next(track["id"] for track in tracks if track["name"] == "Return")
    send = dict(op="edit_routing", track="keys", kind="send", action="add",
                id="wet", tap="pre", target=target, gain_db=-12)
    edits = [group, send, dict(op="edit_curves", changes=changes)]
    preview = mcp("preview_transaction", revision=rev, edits=edits)
    assert preview["changed"] and original == path.read_bytes()
    result = cli("transaction", revision=rev, edits=edits)
    saved = path.read_bytes()
    assert saved != original
    for _, address, low, high in mappings:
        point = mcp("sample_curve", address=address, beat=2)
        assert point["source"] == "rise" and point["value"] == (low + high) / 2
    assert cli("get_parameter", address="track:keys:gain", beat=2)["value"] == -9
    assert mcp("get_parameter", address="send:keys:wet:gain")["value"] == -12
    assert cli("edit_curves", success=False, revision=rev, changes=changes)["code"] == "conflict"
    assert path.read_bytes() == saved
    undone = mcp("undo", revision=result["revision"])
    assert path.read_bytes() == original
    redone = cli("redo", revision=undone["revision"])
    assert path.read_bytes() == saved
    mcp("undo", revision=redone["revision"])
    assert path.read_bytes() == original

    # Skip source identities retained by undo when previewing another import.
    source = {"format": "svg", "text": "M0 1 L1 0"}
    targets = [{"path": 0, "target": address, "from": low, "to": high}
               for _, address, low, high in mappings[:3]]
    preview = cli("preview_curve_import", input=source, options={"length": 4}, targets=targets)
    shape = preview["paths"][0]["source"]
    assert len(preview["changes"]) == 4 and path.read_bytes() == original
    preset = mcp("export_curve", source=shape, format="preset")
    assert path.read_bytes() == original
    batch = dict(revision=preview["revision"], changes=preview["changes"])
    applied = mcp("edit_curves", **batch)
    for _, address, low, high in mappings[:3]:
        sample = cli("sample_curve", address=address, beat=2)
        assert sample["source"] == shape["id"] and abs(sample["value"] - (low + high) / 2) < 1e-6
    cli("undo", revision=applied["revision"])
    assert path.read_bytes() == original
    assert mcp("edit_curves", success=False, **batch)["code"] == "conflict"
    row = mcp("list_resources", filter={"id": "curve_source:" + shape["id"]})
    assert row["resources"][0]["unused"]
    again = mcp("preview_curve_import", input={"format": "preset", "text": preset["text"]},
                targets=targets)
    assert again["paths"][0]["source"]["id"] != shape["id"]
    result = cli("edit_curves", revision=again["revision"], changes=again["changes"])
    mcp("undo", revision=result["revision"])
    assert path.read_bytes() == original
