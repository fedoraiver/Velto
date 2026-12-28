"""Exercise the live event API without a display, device or renderer."""

import hashlib
import json
import time


OBSERVER = '''def run(ctx, mode="watch", since=0):
    import time
    if mode == "denied":
        assert "events" not in ctx and not hasattr(ctx, "events")
        return True
    assert "events.read" in ctx.capabilities
    if mode == "read":
        try:
            ctx.events.read(since, limit=33)
        except ValueError as error:
            assert "1 to 32" in str(error)
        else:
            raise AssertionError("Excessive page accepted")
        return ctx.events.read(since, limit=32)
    if mode == "excess":
        for _ in range(65):
            ctx.events.read()
    if mode == "edit":
        with ctx.transaction() as tx:
            tx.set_track("keys", gain=-4)
            tx.edit("edit_clip", track="keys", clip="a", action="update", start=4)
            tx.add_note("keys", "a", start=2, midi=72)
        return "private result"
    if mode == "recurse":
        ctx.actions.invoke(ctx.trigger.id)
        return
    if mode == "write":
        with ctx.transaction() as tx:
            tx.set_track("keys", mute=True)
        return
    if mode == "ui":
        ctx.log("private log")
        ctx.ui.show_panel("mixer")
        return "private result"
    assert "project" not in ctx and "selection" not in ctx
    assert not any(e.origin == ctx.trigger.id for e in ctx.events.read(since).events)
    with ctx.events.subscribe(topics=["project", "track"], min_interval_ms=10) as sub:
        for _ in range(52):
            page = sub.poll()
            if page.events:
                assert sub.poll().rate_limited
                break
            time.sleep(.06)
        else:
            raise RuntimeError("No live event")
    try:
        sub.poll()
    except RuntimeError:
        pass
    else:
        raise AssertionError("Cancelled subscription remained active")
    if mode == "stale":
        with ctx.transaction() as tx:
            tx.set_track("keys", mute=True)
    return page
'''


def add_fixtures(directory, catalog):
    source = OBSERVER.encode()
    (directory / "observe.py").write_bytes(source)
    for name, permissions in [
        ("watch", ["events.read"]),
        ("write", ["events.read", "project.write", "ui.write", "actions.invoke"]),
        ("blind", []),
    ]:
        catalog["actions"].append({
            "id": "user." + name, "name": name, "description": "Event fixture",
            "permissions": permissions, "path": "observe.py", "timeout_ms": 12000,
            "expose_to_mcp": name == "watch",
            "sha256": hashlib.sha256(source).hexdigest(),
            "inputSchema": {"type": "object", "properties": {
                "mode": {"type": "string"}, "since": {"type": "integer"}}},
        })


def verify_events(path, cli, mcp, wait_for):
    initial = cli("get")
    original = initial["document"]["source"]

    def cursor():
        return cli("get_context", fields=["events"])["events"]["cursor"]

    def start(mode, action="watch", since=0):
        return cli("execute_action", id="user." + action,
                   arguments={"mode": mode, "since": since})

    def finish(started, state="completed"):
        deadline = time.monotonic() + 15
        while True:
            task = cli("get_actions_status", job=started["job"])["tasks"][0]
            if task["state"] != "running":
                assert task["state"] == state, task
                assert task["change_id"] == started["change_id"]
                return task
            assert time.monotonic() < deadline, task
            time.sleep(.05)

    def changes(after, *topics):
        return cli("get_changes", since=after, **({"topics": topics} if topics else {}))["events"]

    def undo():
        cli("undo", revision=cli("source")["revision"])

    def check_batch(events, origin, source, change_id):
        assert {e["topic"] for e in events} >= {"project", "track", "clip", "note"}, events
        assert all((e["origin"], e["source"], e["change_id"]) ==
                   (origin, source, change_id) for e in events), events
        by_topic = {e["topic"]: e["data"] for e in events}
        assert by_topic["track"]["ids"] == ["keys"]
        assert by_topic["clip"]["ids"] == ["keys:a"]
        changed = by_topic["note"]
        assert changed["count"] == 1 and not changed["more"], changed
        notes = {n["id"]: n["source_id"] for n in cli("query", entity="notes")["items"]}
        assert changed["source_ids"] == [notes[n] for n in changed["ids"]]

    # Invalid text retains the last arrangement. A repair publishes only real changes.
    after = initial["cursor"]
    broken = original.replace("tempo 110", "tempo NaN")
    path.write_bytes(broken.encode())
    bad = wait_for(broken, False)
    error, = changes(after)
    assert error["origin"] == "external" and error["data"] == {
        "revision": bad["revision"], "state": "invalid"}
    changed = original.replace('"Piano"', '"Keys"').replace("clip a 1:1", "clip a 2:1")
    changed = changed.replace("note 1:1 60 1", "note 1:1 60 1 88")
    path.write_bytes(changed.encode())
    wait_for(changed)
    events = changes(error["seq"])
    check_batch(events, "external", "external", events[0]["change_id"])
    path.write_bytes(original.encode())
    wait_for(original)

    # One transaction, one revision and one change ID across the affected topics.
    before = cli("get")
    after = before["cursor"]
    batch = dict(revision=before["revision"], edits=[
        dict(op="set_track", track="keys", gain=-5),
        dict(op="edit_clip", action="update", track="keys", clip="a", start=4),
        dict(op="edit_note", action="add", track="keys", clip="a", start=2, midi=72),
    ])
    cli("preview_transaction", **batch)
    assert not changes(after)
    result = mcp("transaction", **batch)
    check_batch(changes(after), "mcp", "mcp", result["change_id"])
    assert all(e["operation"] == "transaction" for e in changes(after))
    undo()
    assert path.read_bytes() == original.encode()
    assert not cli("get")["status"]["can_undo"]

    view = dict(window="one", windowFocus=True, panel="piano", track="keys", clip="a",
                revision=cli("source")["revision"], note_ids=[])
    after = cursor()
    for _ in range(2):
        cli("sync", view=view)
    cli("sync", view={**view, "windowFocus": False})
    focus, selection, blur = changes(after)
    assert focus["topic"] == blur["topic"] == "focus" and focus["data"]["focused"]
    assert not blur["data"]["focused"] and selection["topic"] == "selection"
    assert selection["change_id"] == focus["change_id"] and selection["origin"] == "gui"

    assert finish(start("denied", "blind"))["result"]
    assert finish(start("write"), "failed")["code"] == "denied"
    assert finish(start("recurse", "write"), "failed")["code"] == "denied"
    exhausted = finish(start("excess"), "failed")
    assert exhausted["code"] == "worker" and "excessive script reads" in exhausted["error"], exhausted
    after = cursor()
    skip = cli("subscribe_events", exclude_origin="user.write")["subscription"]
    task = finish(start("edit", "write"))
    events = changes(after)
    check_batch(events, "user.write", "cli", task["change_id"])
    assert [e["data"]["state"] for e in events if e["topic"] == "action"] == ["running", "completed"]
    assert not cli("get_changes", subscription=skip)["events"]
    cli("unsubscribe_events", subscription=skip)
    undo()
    removed, = changes(events[-1]["seq"], "note")
    added, = [event for event in events if event["topic"] == "note"]
    for field in ("ids", "source_ids"):
        assert removed["data"][field] == added["data"][field]
    cli("sync", view=dict(view, revision=cli("source")["revision"]))
    finish(start("ui", "write"))
    public = json.dumps(mcp("get_changes", since=after))
    assert "user.write" not in public and "private result" not in public
    private = json.dumps(changes(after))
    assert "private log" not in private and "private result" not in private
    assert "arguments" not in private and "observe.py" not in private
    page = finish(start("read", since=after))["result"]
    assert all(e["origin"] not in {"user.watch", "user.write"} for e in page["events"])
    assert "mixer" not in json.dumps(page) and "keys:a" not in json.dumps(page)

    # Launch first, then commit from another process. A read can observe the
    # change, but an edit using the job's earlier base must still conflict.
    for mode in ("watch", "stale"):
        job = start(mode, "watch" if mode == "watch" else "write", cursor())
        result = mcp("set_track", revision=job["revision"], track="keys", gain=-13)
        if mode == "watch":
            page = finish(job)["result"]
            assert len(page["events"]) == 2, page
            project, track = page["events"]
            assert project["topic"] == "project" and track["topic"] == "track"
            assert track["data"] == {"revision": result["revision"]}
        else:
            assert finish(job, "failed")["code"] == "conflict"
        undo()
    job = start("watch")
    cli("cancel_action", job=job["job"])
    finish(job, "cancelled")
    assert changes(job["change_id"] - 1)[-1]["data"]["state"] == "cancelled"

    # A throttled poll must not consume anything, even when more events arrive.
    sub = cli("subscribe_events", topics=["selection"], min_interval_ms=60000)["subscription"]
    cli("select", track="keys")
    first = cli("get_changes", subscription=sub)
    assert len(first["events"]) == 1
    cli("select", track="keys", clip="a")
    limited = cli("get_changes", subscription=sub)
    assert limited["rate_limited"] and limited["cursor"] == first["cursor"] < limited["latest"]
    assert mcp("unsubscribe_events", subscription=sub, success=False)["code"] == "invalid"
    cli("unsubscribe_events", subscription=sub)
    assert cli("get_changes", subscription=sub, success=False)["code"] == "invalid"
    assert cli("get_changes", topics=["missing"], success=False)["code"] == "invalid"

    # Fill the ring over real connections, then resume at the matching snapshot.
    after = cursor()
    for i in range(514):
        mcp("select", track="keys", clip="a" if i % 2 else None)
    gap = cli("get_changes", since=after, limit=2)
    assert gap["truncated"] and gap["oldest"] == after + 3
    assert gap["cursor"] == gap["oldest"] + 1
    snap = cli("get")
    assert snap["cursor"] == gap["latest"] and not changes(snap["cursor"])
    result = mcp("execute_action", id="velto.select", arguments={"track": "keys"})
    assert result["status"]["clip"] is None
    selection, action = changes(snap["cursor"])
    assert selection["origin"] == action["origin"] == "velto.select"
    assert selection["source"] == "mcp" and selection["change_id"] == action["change_id"]
    cli("select", track="keys", clip="a")
    assert path.read_bytes() == original.encode()
    print("PASS: live event subscriptions, attribution, isolation, cancellation and cursor recovery")
