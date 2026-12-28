"""Check portable copies through isolated CLI, MCP and trusted script calls."""
import hashlib
import json
from pathlib import Path
from tempfile import TemporaryDirectory

from isolated_session import session
from media_tests import action


SOURCE = b"""velto 1 id original
title "Travel"
tempo 120
meter 4/4
bars 4
media voice "files/one.wav" 2
media extra "files/two.aiff" 1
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
    project = folder / "original.velto"
    project.write_bytes(SOURCE)
    files = folder / "files"
    files.mkdir()
    first = files / "one.wav"
    second = files / "two.aiff"
    first.write_bytes(b"first marker")
    second.write_bytes(b"second marker")
    stamps = [p.stat().st_mtime_ns for p in (first, second)]
    package = folder / "Road copy"
    with session(project) as (_, cli, mcp):
        rev = cli("get")["revision"]
        denied = mcp("collect_project", revision=rev, path=package.name, success=False)
        assert denied["code"] == "denied" and not package.exists(), denied
    with session(project, actions=install(folder), media_dirs=[files]) as (_, cli, mcp):
        rev = cli("get")["revision"]
        rev = cli("edit_media", revision=rev, id="extra", action="delete")["revision"]
        rev = mcp("protect_resource", revision=rev, id="media:extra", protected=True)["revision"]
        source = project.read_bytes()
        request = dict(revision=rev, path=package.name)
        plan = cli("collect_project", **request)
        assert not plan["created"] and len(plan["files"]) == 2 and not package.exists()
        assert action(cli, "collect", revision=rev)["collection"] == plan
        request["preview_id"] = plan["preview_id"]
        second.write_bytes(b"changed bytes")
        assert mcp("collect_project", success=False, **request)["code"] == "conflict"
        assert not package.exists()
        second.write_bytes(b"second marker")
        stamps[1] = second.stat().st_mtime_ns
        result = mcp("collect_project", **request)
        assert result["created"] and result["project_id"] != "original"
        assert Path(result["project"]).samefile(package / "project.velto")
        assert cli("collect_project", success=False, **request)["code"] == "invalid"
        assert cli("get")["revision"] == rev and project.read_bytes() == source
        assert [p.stat().st_mtime_ns for p in (first, second)] == stamps
        assert first.read_bytes() == b"first marker" and second.read_bytes() == b"second marker"
    package.rename(destination)
    settings(destination)
    with session(destination / "project.velto") as (_, cli, mcp):
        state = cli("get")
        assert state["document"]["project"]["id"] == result["project_id"]
        assert not state["status"]["can_undo"] and not state["status"]["can_redo"]
        [old] = mcp("list_resources", filter={"id": "media:extra"})["resources"]
        assert old["protected"] and old["unused"] and not old["in_source"]
        mcp("reuse_resource", revision=state["revision"], id=old["id"])
        sources = cli("get")["document"]["project"]["media"]
        assert all(item["path"].startswith("Media/") for item in sources)
        assert {item["id"]: (destination / item["path"]).read_bytes() for item in sources} == {
            "voice": b"first marker", "extra": b"second marker"}


if __name__ == "__main__":
    with TemporaryDirectory() as original, TemporaryDirectory() as other:
        check(Path(original), Path(other) / "Moved")
    print("PASS: portable project preview, grants, conflicts, original files and moved pool")
