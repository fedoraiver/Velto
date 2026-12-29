"""Exercise reuse and purge across clients in disposable projects only."""
import argparse
import json
import os
from pathlib import Path
from tempfile import TemporaryDirectory

from isolated_session import package_fixture, run_case, session, test_programs, working_source
from resource_tests import snapshot


HEADER = """velto 1 id pool
title "Resource checks"
tempo 120
meter 4/4
bars 8
"""
BASE = HEADER + """track keys "Keys"
end
track pad "Pad"
end
finish
"""
SHARED = HEADER + """media take "Media/first.wav" 2
curve_source rise 2
curve_point rise lo 0 0 linear
curve_point rise hi 2 1 linear
curve_instance a rise 0 2 track:keys:pan map_a -1 1
curve_instance b rise 0 2 track:pad:pan map_b -1 1
track keys "Keys"
  media_clip x 1:1 take 0 1
end
track pad "Pad"
  media_clip y 2:1 take 1 1
end
finish
"""
MEDIA = "media:take"
CURVE = "curve_source:rise"
BACKUPS = dict(enabled=False, interval_seconds=1, keep=10)


def fixture(folder, source=BASE, *, members=None):
    prefs = folder / "prefs"
    prefs.mkdir()
    settings = {"language": "en", "backups": BACKUPS}
    (prefs / "settings.json").write_text(json.dumps(settings), encoding="utf-8")
    return package_fixture(folder / "pool.veltopack", source.encode(), members=members)


def opened(client, project):
    state = client("get")
    doc = state["document"]
    if not project.samefile(doc["file"]):
        raise RuntimeError("The engine is not serving the temporary project")
    assert not doc["error"] and not state["settings_error"], state
    assert not state["status"]["can_undo"] and not state["status"]["can_redo"]
    return state["revision"]


def rows(page):
    result = {row["id"]: row for row in page["resources"]}
    assert len(result) == len(page["resources"]) == page.get("total", len(result)), page
    return result


def shared(client, users, in_source=True):
    pool = rows(client("list_resources"))
    assert pool.keys() == {MEDIA, CURVE}, pool
    for row in pool.values():
        assert row["users"] == users == len({r["instance"] for r in row["references"]}), row
        assert row["unused"] == (users == 0) and row["in_source"] == in_source, row
    return pool


def preview(client, revision, **options):
    plan = client("preview_purge_unused_data", revision=revision, **options)
    assert plan["project_id"] == "pool" and plan["revision"] == revision, plan
    assert set(plan["candidates"]) == {k for k, r in rows(plan).items() if r["candidate"]}
    return plan


def purge(client, plan, *, error=None, **options):
    result = client("purge_unused_data", revision=plan["revision"], preview_id=plan["preview_id"],
                    success=error is None, **options)
    if error:
        assert result["code"] == error, result
    else:
        assert result["purged"] == plan["candidates"], result
        assert result["affected_history"] == plan["affected_history"], result
        assert result["reclaimed_bytes"] == plan["reclaimable_bytes"], result
        assert result["revision"] == plan["revision"] + bool(result["purged"]), result
    return result


def retention(project):
    with session(project) as (_, cli, mcp):
        initial = opened(cli, project)
        base = cli("apply", revision=initial, source=BASE)
        created = mcp("apply", revision=base["revision"], source=SHARED)
        first = shared(cli, 2)
        assert not mcp("query", entity="resources", filter={"unused": True})["items"]
        undone = cli("undo", revision=created["revision"])
        assert working_source(project).read_bytes() == BASE.encode()
        for key, row in shared(mcp, 0, False).items():
            assert row["version"] == first[key]["version"]
        rev = mcp("redo", revision=undone["revision"])["revision"]
        assert working_source(project).read_bytes() == SHARED.encode() and shared(cli, 2) == first
        for client, reader, track, curve, count in [(cli, mcp, "keys", "a", 1), (mcp, cli, "pad", "b", 0)]:
            clip = next(r["instance"] for r in first[MEDIA]["references"] if r["track"] == track)
            edits = [
                dict(op="edit_clip", action="delete", track=track, clip=clip),
                dict(op="edit_curves", changes=[dict(action="delete_instance", id=curve)]),
            ]
            rev = client("transaction", revision=rev, edits=edits)["revision"]
            shared(reader, count)
        text = working_source(project).read_bytes().decode()
        changed = text.replace('"Media/first.wav" 2', '"Media/first.wav" 3').replace(
            "hi 2 1 linear", "hi 2 0.5 linear")
        rev = cli("apply", revision=rev, source=changed)["revision"]
        latest = shared(mcp, 0)
        for key, row in latest.items():
            assert row["version"] != first[key]["version"]
            assert set(row["versions"]) == {first[key]["version"], row["version"]}
        rev = mcp("apply", revision=rev, source=BASE)["revision"]

        # Observe the actual eviction boundary rather than assuming enough edits ran.
        for tempo in range(121, 141):
            rev = cli("set_tempo", revision=rev, tempo=tempo)["revision"]
            if tempo == 139:
                assert all(r["history"] == ["undo:20"] for r in rows(preview(mcp, rev)).values())
        assert set(preview(mcp, rev)["candidates"]) == {MEDIA, CURVE}
        retained = shared(cli, 0, False)
        for key, row in retained.items():
            assert row["version"] == latest[key]["version"]
            assert row["versions"] == latest[key]["versions"]
        cli("save_package", revision=rev)
    return first, retained


def reuse_and_history(project, first, retained):
    with session(project) as (_, cli, mcp):
        rev = opened(mcp, project)
        assert shared(cli, 0, False) == retained
        initial = working_source(project).read_bytes()
        rev = cli("set_tempo", revision=rev, tempo=141)["revision"]
        middle = working_source(project).read_bytes()
        rev = mcp("reuse_resource", revision=rev, id=MEDIA, version=first[MEDIA]["version"],
                  track="pad", start=4)["revision"]
        instance = dict(id="again", source="rise", start=2, length=2, target="track:keys:pan",
                        transform={"id": "map_again", "from": -1, "to": 1})
        rev = cli("reuse_resource", revision=rev, id=CURVE, version=first[CURVE]["version"],
                  instance=instance)["revision"]
        restored = shared(mcp, 1)
        for key, row in restored.items():
            assert row["version"] == first[key]["version"]
            assert set(row["versions"]) == set(retained[key]["versions"])
        assert restored[CURVE]["references"][0]["instance"] == "again"
        assert restored[MEDIA]["references"][0]["track"] == "pad"
        assert "Media/first.wav" in cli("get")["document"]["source"]

        # Removing the two resource states will join identical states between tempo edits.
        rev = mcp("apply", revision=rev, source=middle.decode())["revision"]
        rev = cli("set_tempo", revision=rev, tempo=142)["revision"]
        before = working_source(project).read_bytes()
        rev = cli("reuse_resource", revision=rev, id=MEDIA, version=retained[MEDIA]["version"],
                  track="keys")["revision"]
        rev = mcp("undo", revision=rev)["revision"]
        assert working_source(project).read_bytes() == before
        normal = preview(cli, rev)
        assert not normal["candidates"] and not normal["affected_history"]
        assert set(rows(normal)[MEDIA]["history"]) == {"undo:2", "undo:3", "redo:1"}
        assert rows(normal)[CURVE]["history"] == ["undo:2"]
        purge(mcp, normal)
        purge(cli, normal, error="conflict")

        old = preview(mcp, rev, include_history=True)
        force = preview(cli, rev, include_history=True, recursive=True)
        assert set(force["candidates"]) == {MEDIA, CURVE}
        assert set(force["affected_history"]) == {"undo:2", "undo:3", "redo:1"}
        purge(cli, old, error="conflict", confirm_history=True)
        purge(mcp, force, error="invalid")
        state = cli("get")
        assert state["revision"] == rev and working_source(project).read_bytes() == before
        assert state["status"]["can_undo"] and state["status"]["can_redo"]
        shared(cli, 0, False)
        done = purge(mcp, force, confirm_history=True)
        purge(cli, force, error="conflict", confirm_history=True)
        assert not rows(cli("list_resources")) and working_source(project).read_bytes() == before
        state = mcp("get")
        assert state["status"]["can_undo"] and not state["status"]["can_redo"]
        undo = cli("undo", revision=done["revision"])
        assert working_source(project).read_bytes() == middle
        undo = mcp("undo", revision=undo["revision"])
        assert working_source(project).read_bytes() == initial and not undo["status"]["can_undo"]
        assert not rows(mcp("list_resources"))


def lifecycle(folder):
    project = fixture(folder, SHARED, members={"Media/first.wav": b"shared marker"})
    reuse_and_history(project, *retention(project))
    print("PASS: shared users, undo, redo, eviction, reopen, versioned reuse and history consent")


def retained_media(folder):
    # The package must own the media before any edit or redo state can reference it.
    source = BASE.replace('track keys', 'media take "Media/pending.wav" 1\ntrack keys')
    project = fixture(folder, source, members={"Media/pending.wav": b"retained marker"})
    with session(project) as (_, cli, _):
        change = cli("apply", revision=opened(cli, project), source=BASE)
        cli("save_package", revision=change["revision"])
    return project


def ordinary_history(folder):
    # The pre-add and post-delete texts will both match the purged document.
    project = retained_media(folder)
    with session(project) as (_, cli, mcp):
        rev = opened(cli, project)
        rev = mcp("set_tempo", revision=rev, tempo=121)["revision"]
        middle = working_source(project).read_bytes()
        rev = cli("reuse_resource", revision=rev, id=MEDIA)["revision"]
        rev = mcp("apply", revision=rev, source=middle.decode())["revision"]
        rev = cli("set_tempo", revision=rev, tempo=122)["revision"]
        last = working_source(project).read_bytes()
        rev = mcp("undo", revision=rev)["revision"]
        rev = cli("undo", revision=rev)["revision"]
        plan = preview(mcp, rev)
        assert plan["candidates"] == [MEDIA] and plan["affected_history"] == []
        rev = purge(cli, plan)["revision"]
        assert working_source(project).read_bytes() == middle
        steps = [(mcp, "redo", last), (cli, "undo", middle), (mcp, "undo", BASE.encode())]
        for client, op, expected in steps:
            step = client(op, revision=rev)
            assert step["revision"] == rev + 1 and working_source(project).read_bytes() == expected, step
            rev = step["revision"]
        assert not step["status"]["can_undo"] and not rows(cli("list_resources"))
    print("PASS: ordinary purge leaves both neighboring tempo edits reachable")


def sparse_purge(folder):
    # Only the marked rows may disappear. Keep the BOM, CRLFs and missing final newline.
    lines = """velto 1 id pool
title "Sparse declarations"
tempo 120
meter 4/4
bars 8
// Before the last point
>curve_point rise hi 2 1 linear
curve_source hold 2
// Before the media declaration
>media take "Media/original.wav" 2
// After the media declaration
media pending "Media/pending.wav" 1
curve_point hold left 0 1 linear
>curve_source rise 2
// Between sources
media live "Media/original.wav" 2
track keys "Keys"
  media_clip used 1:1 live 0 1
end
>curve_point rise lo 0 0 linear
// Keep this point and its comment
curve_point hold right 2 0 linear // keep
finish""".splitlines()
    source = "\ufeff" + "\r\n".join(line.removeprefix(">") for line in lines)
    expected = "\ufeff" + "\r\n".join(line for line in lines if not line.startswith(">"))
    project = fixture(folder, source, members={"Media/original.wav": b"live marker",
                                               "Media/pending.wav": b"backup marker"})
    original = folder / "Media" / "original.wav"
    original.parent.mkdir()
    original.write_bytes(b"external sentinel")
    stamp = original.stat().st_mtime_ns
    with session(project) as (_, cli, mcp):
        rev = opened(cli, project)
        unlocked = preview(mcp, rev)
        assert "curve_source:hold" in unlocked["candidates"]
        rev = cli("protect_resource", revision=rev, id="curve_source:hold", protected=True)["revision"]
        purge(mcp, unlocked, error="conflict")
        before = preview(cli, rev)
        mcp("set_settings", backups={**BACKUPS, "enabled": True})
        backup = snapshot(cli, rev)
        cli("set_settings", backups=BACKUPS)
        purge(mcp, before, error="conflict")

        # An unpublished backup still needs the resource. Leave it in place throughout.
        pending = folder / "prefs" / "settings.backups" / "pending.velto-backup"
        pending.write_text(BASE.replace("finish", 'media pending "Media/pending.wav" 1\nfinish'),
                           encoding="utf-8")
        plan = preview(mcp, rev, recursive=True)
        items = rows(plan)
        assert set(plan["candidates"]) == {MEDIA, CURVE}, plan
        assert items["curve_source:hold"]["reasons"] == ["protected"]
        assert items["media:live"]["reasons"] == ["in_use"]
        assert items["media:pending"]["reasons"] == ["backup"]
        assert all(backup in row["backups"] for row in items.values())
        assert items[MEDIA]["dependencies"] == [] and len(items[CURVE]["dependencies"]) == 1
        assert working_source(project).read_bytes() == source.encode()
        done = purge(cli, plan)
        assert working_source(project).read_bytes() == expected.encode()
        assert not mcp("get")["status"]["can_undo"]
        assert set(rows(mcp("list_resources"))) == set(items) - {MEDIA, CURVE}
        copy = folder / "recovered.veltopack"
        mcp("recover_backup", revision=done["revision"], id=backup, path=str(copy))
        cli("save_package", revision=done["revision"])
        assert pending.is_file()
    with session(project) as (_, cli, mcp):
        rev = opened(cli, project)
        assert not preview(mcp, rev)["candidates"]
        assert working_source(project).read_bytes() == expected.encode()
    with session(copy) as (_, cli, mcp):
        opened(mcp, copy)
        recovered = rows(cli("list_resources"))
        assert recovered.keys() == items.keys() and recovered["curve_source:hold"]["protected"]
        for key in (MEDIA, CURVE):
            assert recovered[key]["version"] == items[key]["version"]
    assert original.read_bytes() == b"external sentinel" and original.stat().st_mtime_ns == stamp
    print("PASS: protected and backup dependencies, sparse purge, exact text and external original")


def manager(folder):
    programs = test_programs(("velto-ui",))
    project = retained_media(folder)
    with session(project) as (port, cli, mcp):
        rev = opened(cli, project)
        added = cli("reuse_resource", revision=rev, id=MEDIA)
        rev = mcp("undo", revision=added["revision"])["revision"]
        doc = cli("get")["document"]
        run_case("velto-ui", "resources::tests::live_resource_manager", "--ignored",
                 programs=programs, env={**os.environ, "VELTO_RESOURCE_PORT": port,
                                        "VELTO_RESOURCE_PROJECT": doc["file"]})
        row = rows(cli("list_resources"))[MEDIA]
        assert row["users"] == 1 and row["references"][0]["track"] == "keys"
        mcp("undo", revision=rev + 1)
        assert working_source(project).read_bytes() == BASE.encode() and rows(cli("list_resources"))[MEDIA]["unused"]
    print("PASS: Resource Manager preview, cancellation, reuse, find users and MCP undo")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--gui", action="store_true", help="also click the headless Resource Manager")
    args = parser.parse_args()
    cases = [lifecycle, ordinary_history, sparse_purge]
    if args.gui:
        cases.append(manager)
    for case in cases:
        with TemporaryDirectory() as root:
            case(Path(root))
