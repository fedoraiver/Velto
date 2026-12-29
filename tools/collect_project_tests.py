"""Check portable copies through isolated CLI, MCP and trusted script calls."""
import hashlib
import json
from pathlib import Path
from tempfile import TemporaryDirectory

from isolated_session import package_fixture, package_members, session, working_source
from media_tests import action


SOURCE = b"""velto 1 id original
title "Travel"
tempo 120
meter 4/4
bars 4
media voice "Media/one.wav" 2
media extra "Media/two.aiff" 1
track lead "Lead"
  media_clip part 1:1 voice 0 1
end
finish
"""
WORKER = b'''def run(ctx):
    ctx.actions.invoke("velto.collect_project", path="Road copy")
'''


def install(folder):
    (folder / "collect.py").write_bytes(WORKER)
    manifest = folder / "trusted.json"
    manifest.write_text(json.dumps({"actions": [{
        "id": "user.collect", "name": "Collect", "description": "Review a portable copy",
        "path": "collect.py", "sha256": hashlib.sha256(WORKER).hexdigest(),
        "permissions": ["project.read", "media.read", "plugins.read",
                        "files.read", "files.write", "actions.invoke"],
    }]}), encoding="utf-8")
    return manifest


def settings(folder):
    (folder / "prefs").mkdir()
    (folder / "prefs/settings.json").write_text(
        json.dumps({"language": "en", "backups": {"enabled": False}}), encoding="utf-8")


def check(folder, destination):
    settings(folder)
    members = {"Media/one.wav": b"first marker", "Media/two.aiff": b"second marker"}
    project = package_fixture(folder / "original.veltopack", SOURCE, members=members)
    source = working_source(project)
    files = source.parent / "Media"
    first = files / "one.wav"
    second = files / "two.aiff"
    archive = folder / "Road copy"
    package = folder / "Road copy.veltopack"
    with session(project, actions=install(folder)) as (_, cli, mcp):
        stamps = [p.stat().st_mtime_ns for p in (first, second)]
        rev = cli("get")["revision"]
        rev = cli("edit_media", revision=rev, id="extra", action="delete")["revision"]
        rev = mcp("protect_resource", revision=rev, id="media:extra", protected=True)["revision"]
        before = source.read_bytes()
        request = dict(revision=rev, path=archive.name)
        plan = cli("collect_project", **request)
        assert not plan["created"] and len(plan["files"]) == 2 and not archive.exists()
        assert action(cli, "collect", revision=rev)["collection"] == plan
        request["preview_id"] = plan["preview_id"]
        second.write_bytes(b"changed bytes")
        assert mcp("collect_project", success=False, **request)["code"] == "conflict"
        assert not archive.exists()
        second.write_bytes(b"second marker")
        stamps[1] = second.stat().st_mtime_ns
        request["preview_id"] = cli("collect_project", revision=rev, path=archive.name)["preview_id"]
        result = mcp("collect_project", **request)
        assert result["created"] and result["project_id"] != "original"
        assert Path(result["project"]).samefile(archive / "project.velto")
        assert cli("collect_project", success=False, **request)["code"] == "invalid"
        # Directory archives are export material only. Move and open an independent package.
        request = dict(revision=rev, path=str(package), media_mode="copy")
        plan = mcp("pack_project", **request)
        assert not plan["created"] and not package.exists()
        result = cli("pack_project", preview_id=plan["preview_id"], **request)
        assert result["created"] and Path(result["project"]).samefile(package)
        assert cli("get")["revision"] == rev and source.read_bytes() == before
        assert [p.stat().st_mtime_ns for p in (first, second)] == stamps
        assert first.read_bytes() == b"first marker" and second.read_bytes() == b"second marker"
    assert package_members(project) == {"project.velto": SOURCE, **members}
    package.rename(destination)
    settings(destination.parent)
    with session(destination) as (_, cli, mcp):
        state = cli("get")
        assert state["document"]["project"]["id"] == result["project_id"]
        assert not state["status"]["can_undo"] and not state["status"]["can_redo"]
        [old] = mcp("list_resources", filter={"id": "media:extra"})["resources"]
        assert old["protected"] and old["unused"] and not old["in_source"]
        mcp("reuse_resource", revision=state["revision"], id=old["id"])
        sources = cli("get")["document"]["project"]["media"]
        assert all(item["path"].startswith("Media/") for item in sources)
        root = working_source(destination).parent
        assert {item["id"]: (root / item["path"]).read_bytes() for item in sources} == {
            "voice": b"first marker", "extra": b"second marker"}


if __name__ == "__main__":
    with TemporaryDirectory() as original, TemporaryDirectory() as other:
        check(Path(original), Path(other) / "Moved.veltopack")
    print("PASS: archive and package previews, conflicts, original files and moved pool")
