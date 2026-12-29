"""Verify shared routing commands and graph metadata using an isolated project."""

from pathlib import Path
import tempfile

from isolated_session import package_fixture, session, working_source


SOURCE = """velto 1 id routing_acceptance
title "Routing acceptance"
tempo 120
meter 4/4
bars 2
track low_kick "Low Kick"
end
track soft_hats "Soft Hats"
end
track bus "Bus"
    insert trim 0
    insert duck 0
end
track room "Room"
end
// Synthetic class ID for a bypassed effect with no module or stored state.
plugin_device duck_placeholder bus duck vst3 F1030000000000000000000000000002 - bypass
finish
"""


def read_state(path, cli, mcp):
    state = cli("get")
    assert mcp("get") == state, "CLI and MCP returned different project state"
    document = state["document"]
    assert document["error"] is None, document["error"]
    assert path.read_bytes() == document["source"].encode("utf-8")
    status = state["status"]
    assert not status["playing"] and not status["exports"] and status["export"] is None, status
    assert status["devices"]["input"] is None and status["devices"]["output"] is None, status
    return state


def tracks(state):
    return {track["id"]: track for track in state["document"]["project"]["tracks"]}


def check_outputs(state, low_kick=None, soft_hats=None):
    expected = dict(low_kick=low_kick, soft_hats=soft_hats, bus=None, room=None)
    actual = {key: track["output"] for key, track in tracks(state).items()}
    assert actual == expected, actual


def read_graph(cli, mcp, revision, selected):
    fields = ["graph", "selection"]
    context = cli("get_context", fields=fields)
    assert mcp("get_context", fields=fields) == context, context
    assert context["revision"] == revision, context
    assert context["selection"]["track"] == selected, context["selection"]
    graph = context["graph"]
    levels = graph["channel_levels"]
    by_channel = {node: level for level, group in enumerate(levels) for node in group}
    required = [node for node in graph["order"] if node.startswith("channel:")]
    assert len(required) == sum(map(len, levels)) and set(by_channel) == set(required)
    for edge in graph["edges"]:
        if edge.get("enabled") and edge["to"] != "master":
            source, target = (f"channel:{edge[k].split(':')[1]}" for k in ("from", "to"))
            assert by_channel[source] < by_channel[target], (levels, edge)
    return graph["edges"]


def check_bus_inputs(edges, sources):
    # The selected Bus receives its main inputs at the first insert.
    inputs = sorted(edge["from"] for edge in edges
                    if edge["kind"] == "output" and edge["to"] == "insert:bus:trim")
    assert inputs == [f"channel:{source}" for source in sources], inputs


def change(call, op, before, **fields):
    revision = before["revision"]
    result = call(op, revision=revision, **fields)
    assert result["revision"] == revision + 1, (op, fields, result)


def check_rejected_outputs(path, cli, mcp, connected, stale_revision):
    for call, track, output, revision, code in (
        (cli, "low_kick", "low_kick", connected["revision"], "invalid"),
        (mcp, "bus", "low_kick", connected["revision"], "invalid"),
        (cli, "soft_hats", "missing", connected["revision"], "invalid"),
        (mcp, "soft_hats", "@master", stale_revision, "conflict"),
    ):
        result = call("edit_track", success=False, action="update", track=track,
                      output=output, revision=revision)
        assert result["code"] == code, (track, output, result)
        assert read_state(path, cli, mcp) == connected, (track, output)


def check_history(path, cli, mcp, original, first, connected):
    current = connected
    for call, op, target, undo, redo in (
        (cli, "undo", first, True, True),
        (mcp, "undo", original, False, True),
        (cli, "redo", first, True, True),
        (mcp, "redo", connected, True, False),
    ):
        change(call, op, current)
        current = read_state(path, cli, mcp)
        assert current["document"] == dict(target["document"], revision=current["revision"]), op
        status = current["status"]
        assert (status["can_undo"], status["can_redo"]) == (undo, redo), status
    return current


def check_placeholder(cli, mcp):
    listing = cli("list_plugin_devices")
    assert mcp("list_plugin_devices") == listing, listing
    device, = listing["devices"]
    assert (device["instance_id"], device["track"], device["slot"], device["format"]) == (
        "duck_placeholder", "bus", "duck", "vst3"
    ), device
    assert device["bypassed"] and not device["bound"] and not device["load_authorized"], device
    status = cli("list_plugin_hosts")
    assert not status["busy"] and not status["hosts"] and not status["failed"], status
    assert not listing["editors"], listing


def check_secondary_routes(path, cli, mcp, cleared):
    change(mcp, "edit_routing", cleared, action="add", track="low_kick", kind="send",
           id="room_feed", target="room", tap="pre", gain_db=-9)
    sent = read_state(path, cli, mcp)
    check_outputs(sent, low_kick="bus")
    expected_send = dict(id="room_feed", target="room", tap="pre", gain_db=-9)
    assert tracks(sent)["low_kick"]["sends"] == [expected_send]

    change(cli, "set_parameter", sent, address="send:low_kick:room_feed:gain", value=-6)
    adjusted = read_state(path, cli, mcp)
    change(mcp, "edit_routing", adjusted, action="add", track="soft_hats", kind="send",
           id="duck_key", target="bus:duck:2", tap="post", gain_db=-3)
    current = read_state(path, cli, mcp)
    check_outputs(current, low_kick="bus")
    routed = tracks(current)
    assert routed["low_kick"]["sends"] == [dict(expected_send, gain_db=-6)]
    assert routed["soft_hats"]["sends"] == [
        dict(id="duck_key", target="bus:duck:2", tap="post", gain_db=-3)
    ]

    edges = read_graph(cli, mcp, current["revision"], "bus")
    check_bus_inputs(edges, ["low_kick"])
    for expected in (
        {"id": "send:low_kick:room_feed", "from": "channel:low_kick", "to": "channel:room",
         "kind": "send", "tap": "pre", "gain_db": -6},
        {"id": "send:soft_hats:duck_key", "from": "channel:soft_hats", "to": "insert:bus:duck",
         "kind": "sidechain", "tap": "post", "gain_db": -3, "input_bus": 2},
    ):
        edge, = (row for row in edges if row.get("id") == expected["id"])
        assert {key: edge[key] for key in expected} == expected, edge
    check_placeholder(cli, mcp)


def verify(package):
    path = working_source(package)
    with session(package) as (_, cli, mcp):
        original = read_state(path, cli, mcp)
        check_outputs(original)

        # The track header and mixer use the same revision-checked edit.
        change(cli, "edit_track", original, action="update", track="low_kick", output="bus")
        first = read_state(path, cli, mcp)
        check_outputs(first, low_kick="bus")
        change(mcp, "edit_track", first, action="update", track="soft_hats", output="bus")

        cli("select", track="bus")
        connected = read_state(path, cli, mcp)
        assert connected["revision"] == first["revision"] + 1, connected
        check_outputs(connected, low_kick="bus", soft_hats="bus")
        check_bus_inputs(read_graph(cli, mcp, connected["revision"], "bus"), ["low_kick", "soft_hats"])
        check_rejected_outputs(path, cli, mcp, connected, first["revision"])
        restored = check_history(path, cli, mcp, original, first, connected)
        cli("save_package", revision=restored["revision"])

    with session(package) as (_, cli, mcp):
        reopened = read_state(path, cli, mcp)
        assert reopened["document"] == dict(restored["document"], revision=reopened["revision"])
        assert not reopened["status"]["can_undo"] and not reopened["status"]["can_redo"]
        mcp("select", track="bus")
        change(cli, "edit_track", reopened, action="update", track="soft_hats", output="@master")
        cleared = read_state(path, cli, mcp)
        check_outputs(cleared, low_kick="bus")
        edges = read_graph(cli, mcp, cleared["revision"], "bus")
        check_bus_inputs(edges, ["low_kick"])
        hats_outputs = [edge["to"] for edge in edges
                        if edge["from"] == "channel:soft_hats" and edge["kind"] == "output"]
        assert hats_outputs == ["master"], hats_outputs
        check_secondary_routes(path, cli, mcp, cleared)

    print("PASS: isolated routing edits, history, persisted outputs, sends and sidechains")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="Velto routing ") as directory:
        path = Path(directory).resolve() / "routing.veltopack"
        package_fixture(path, SOURCE.replace("\n", "\r\n").encode("utf-8"))
        verify(path)
