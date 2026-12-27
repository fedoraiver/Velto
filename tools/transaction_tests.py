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
    cli("undo", revision=reverted["revision"])
    assert path.read_bytes() == original_bytes
    assert mcp("get")["document"]["project"] == original["document"]["project"]
    status = original["status"]
    if status["track"] is not None:
        cli("select", track=status["track"], clip=status["clip"])
