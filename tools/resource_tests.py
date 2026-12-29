"""Verify resource protection, undo and recovery through isolated CLI and MCP sessions."""
from pathlib import Path
from tempfile import TemporaryDirectory
import time

from isolated_session import package_fixture, package_members, session, working_source


SOURCE = """velto 1 id fixture
title "Resource lifecycle"
tempo 120
meter 4/4
bars 4
media take "Media/original.wav" 5
track keys "Keys"
end
finish
"""
PATTERN = """pattern shared 1
  note 1:1 60 1 90 id event
end
"""
RESOURCE = "pattern:shared"


def entry(client):
    page = client("list_resources", filter={"id": RESOURCE})
    assert page["total"] == 1, page
    return page["resources"][0]


def snapshot(client, revision):
    deadline = time.monotonic() + 45
    while True:
        result = client("list_backups")
        assert not result["backup_error"], result
        for backup in result["backups"]:
            if backup["revision"] == revision:
                return backup["id"]
        if time.monotonic() >= deadline:
            raise AssertionError((revision, result))
        time.sleep(0.15)


def verify(folder):
    package = package_fixture(folder / "original.veltopack", SOURCE.encode(),
                              members={"Media/original.wav": b"embedded data"})
    project = working_source(package)
    original = folder / "original.wav"
    restored = folder / "restored"
    restored.mkdir()
    original.write_bytes(b"untouched external data")
    with session(package) as (_, cli, mcp):
        cli("set_settings", backups={"enabled": True, "interval_seconds": 1, "keep": 10})
        revision = cli("get")["revision"]
        created = SOURCE.replace("finish", PATTERN + "finish").replace(
            'track keys "Keys"\n', 'track keys "Keys"\n  clip a 1:1 shared\n  clip b 2:1 shared\n')
        change = mcp("apply", source=created, revision=revision)
        active = entry(cli)
        assert active["users"] == 2
        reverted = cli("undo", revision=change["revision"])
        unused = entry(mcp)
        assert unused["unused"] and unused["version"] == active["version"]
        assert project.read_bytes() == SOURCE.encode()
        again = mcp("redo", revision=reverted["revision"])
        assert entry(cli)["users"] == 2
        cli("undo", revision=again["revision"])
        assert entry(mcp)["unused"]
        revision = cli("get")["revision"]
        saved = {}
        for protected in (True, False):
            mcp("protect_resource", id=RESOURCE, revision=revision, protected=protected)
            revision = cli("get")["revision"]
            assert entry(mcp)["protected"] == protected
            assert project.read_bytes() == SOURCE.encode()
            saved[protected] = snapshot(cli, revision)
        assert saved[True] != saved[False]
        for protected, backup in saved.items():
            mcp("recover_backup", id=backup, revision=revision,
                path=str(restored / f"copy-{protected}.veltopack"))
        assert cli("get")["revision"] == revision

    for protected in (True, False):
        copy = restored / f"copy-{protected}.veltopack"
        with session(copy) as (_, cli, mcp):
            row = entry(mcp)
            assert row["protected"] == protected and row["unused"]
            assert row["version"] == active["version"]
            current = cli("get")
            assert current["document"]["project"]["id"] != "fixture"
            revision = current["revision"]
            media = mcp("check_media", id="take", revision=revision)
            assert media["items"] == [{"id": "take", "state": "available"}]
            before = working_source(copy).read_bytes()
            cli("reuse_resource", revision=revision, id=RESOURCE, track="keys", start=4)
            assert entry(mcp)["users"] == 1
            assert cli("reuse_resource", success=False, revision=revision, id=RESOURCE,
                       track="keys", start=8)["code"] == "conflict"
            mcp("undo", revision=cli("get")["revision"])
            assert working_source(copy).read_bytes() == before and entry(cli)["unused"]
    assert original.read_bytes() == b"untouched external data"
    assert package_members(package)["project.velto"] == SOURCE.encode()


if __name__ == "__main__":
    with TemporaryDirectory() as root:
        verify(Path(root))
    print("PASS: shared pattern, undo, protection-only backups, media paths and reuse")
