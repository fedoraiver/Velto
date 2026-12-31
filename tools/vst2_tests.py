"""Verify offline VST2 project operations through prebuilt CLI and engine binaries."""

import hashlib
from pathlib import Path
import platform
import sys
import tempfile

from instrument_parts_tests import check_history, read_project
from isolated_session import package_fixture, session, working_source


INSTANCE = "fl_multi"
CLASS_ID = "F123ABCD"
PLUGIN_ID = f"vst2_{CLASS_ID}"
FINGERPRINT = "1" * 64
VST3_CLASS = "0123456789ABCDEF0123456789ABCDEF"
CLAP_CLASS = "org.example.LegacyFx"
LEGACY = {
    "legacy_vst3": ("vst3", VST3_CLASS, f"vst3_{VST3_CLASS}"),
    "legacy_clap": ("clap", CLAP_CLASS, f"clap_{hashlib.sha256(CLAP_CLASS.encode()).hexdigest()}"),
}
PARTS = [
    dict(id=f"out{output}", instance=INSTANCE,
         track="keys" if output == 1 else f"return{output}",
         name=f"OUT {output}", midi_channel=output, output=output, mixer_insert=output)
    for output in range(1, 17)
]
ADDRESSES = [f"plugin:{INSTANCE}:vst2_7", "plugin:legacy_vst3:vst3_7", "plugin:legacy_clap:clap_7"]


def make_project(root):
    blobs = {}

    def stream(label):
        data = label.encode("utf-8")
        digest = hashlib.sha256(data).hexdigest()
        blobs[f".velto-resources/{digest}.blob"] = data
        return f"sha256:{len(data)}:{digest}"

    tracks = [f'track {part["track"]} "{part["name"]}"\nend' for part in PARTS]
    tracks.append('track legacy "Legacy effects"\n    insert v3 0\n    insert cp 0\nend')
    source = [
        "velto 1 id offline_vst2", 'title "FL Studio Multi offline routing"', "tempo 120",
        "meter 4/4", "bars 2", *tracks,
        f"plugin_device legacy_vst3 legacy v3 vst3 {VST3_CLASS} - bypass",
        f'plugin_device legacy_clap legacy cp clap "{CLAP_CLASS}" - bypass',
        f"plugin_state legacy_vst3 {LEGACY['legacy_vst3'][2]} 1 "
        f"{stream('VST3 component')} {stream('VST3 controller')}",
        f"plugin_state legacy_clap {LEGACY['legacy_clap'][2]} 1 {stream('CLAP component')}",
        f"plugin_state {INSTANCE} {PLUGIN_ID} 1 {stream('VST2 component')} // offline state",
        "curve_source shape 2", "curve_point shape a 0 0 linear", "curve_point shape b 2 1 hold",
        "finish", "",
    ]
    # Track declarations span several lines. Apply the fixture's line ending
    # once, across both the embedded lines and the outer declaration joins.
    data = "\n".join(source).replace("\n", "\r\n").encode("utf-8")
    assert b"\n" not in data.replace(b"\r\n", b"")
    return package_fixture(root / "FL Multi.veltopack", data, members=blobs), blobs


def inspect_clients(cli, mcp):
    capabilities = cli("list_capabilities")
    assert mcp("list_capabilities") == capabilities
    for capability in ("plugin_discovery", "plugin_devices"):
        assert set(capabilities[capability]["formats"]) == {"vst2", "vst3", "clap"}
    hosts = capabilities["plugin_hosts"]
    v2 = hosts["formats"]["vst2"]
    assert not v2["requires_bridge"] and v2["dynamic_buses"], v2
    assert v2["bus_layout"] == "vst2_pin_pairs" and "save_state" in hosts["actions"], hosts
    assert capabilities["plugin_editor"]["auto_save"]["formats"] == ["vst3"]
    assert capabilities["plugin_devices"]["instrument_parts"]["output"] == "positive_u32"
    catalog = cli("list_plugins")
    assert mcp("list_plugins") == catalog
    assert not catalog["busy"] and not catalog["discovered"] and not catalog["modules"], catalog
    status = cli("list_plugin_hosts")
    assert mcp("list_plugin_hosts") == status
    assert set(status["formats"]) == set(status["format_diagnostics"]) == {"vst2", "vst3", "clap"}
    assert not status["busy"] and not status["hosts"] and not status["failed"], status


def inspect_devices(cli, mcp, *, placed, parts):
    listing = cli("list_plugin_devices")
    assert mcp("list_plugin_devices") == listing
    assert listing["parts"] == parts and not listing["editors"], listing
    devices = {row["instance_id"]: row for row in listing["devices"]}
    expected = dict(LEGACY)
    if placed:
        expected[INSTANCE] = ("vst2", CLASS_ID, PLUGIN_ID)
        assert not listing["unplaced"], listing
        vst2 = devices[INSTANCE]
        assert (vst2["slot"], vst2["track"], vst2["fingerprint"]) == (
            INSTANCE, "keys", FINGERPRINT
        ), vst2
    else:
        vst2, = listing["unplaced"]
        assert (vst2["instance_id"], vst2["format"], vst2["plugin_id"], vst2["state_version"]) == (
            INSTANCE, "vst2", PLUGIN_ID, 1
        ), vst2
    assert devices.keys() == expected.keys(), devices
    for instance, row in devices.items():
        assert (row["format"], row["class_id"], row["plugin_id"]) == expected[instance], row
        assert row["state_version"] == 1 and row["preset"] and row["preset_version"], row
        assert not row["bound"] and not row["load_authorized"] and not row["gui_authorized"], row
        assert row["bypassed"] == (instance in LEGACY), row
    return vst2


def inspect_routing(cli, mcp):
    context = cli("get_context", fields=["graph"])
    assert mcp("get_context", fields=["graph"]) == context
    edges = context["graph"]["edges"]
    links = {(edge["kind"], edge["from"], edge["to"]) for edge in edges}
    assert ("insert", f"insert:keys:{INSTANCE}", "channel:keys") in links
    assert ("output", "channel:keys", "master") in links
    sends = {edge["id"]: edge for edge in edges if edge["kind"] == "send"}
    assert len(sends) == 15, sends
    assert not any(edge["kind"] == "sidechain" for edge in edges)
    for output in range(2, 17):
        edge = sends[f"send:keys:part_out{output}"]
        assert (edge["from"], edge["to"], edge["output_bus"], edge["tap"]) == (
            f"insert:keys:{INSTANCE}", f"channel:return{output}", output - 1,
            f"{INSTANCE}:{output - 1}"
        ), edge


def inspect_curves(cli, mcp):
    for address in ADDRESSES:
        sample = cli("sample_curve", address=address, beat=1)
        assert mcp("sample_curve", address=address, beat=1) == sample
        assert sample["value"] == 0.5, sample


def verify(root):
    package, blobs = make_project(root)
    path = working_source(package)
    empty_plugins = root / "empty-plugins"
    empty_plugins.mkdir()
    # An explicit empty root replaces default plug-in search folders.
    with session(package, vst3_dirs=[empty_plugins]) as (_, cli, mcp):
        initial = read_project(path, cli)
        inspect_clients(cli, mcp)
        unplaced = inspect_devices(cli, mcp, placed=False, parts=[])
        place = dict(action="place", instance=INSTANCE, track="keys", format="vst2",
                     class_id=CLASS_ID.lower(), fingerprint=FINGERPRINT)
        revision = initial["revision"]
        for invalid in [dict(place, class_id="00000000"), dict(place, class_id=VST3_CLASS),
                        dict(place, fingerprint="xyz")]:
            reply = cli("edit_plugin_device", revision=revision, success=False, **invalid)
            assert reply["code"] == "invalid", reply
            assert read_project(path, mcp) == initial

        edits = [dict(op="edit_plugin_device", **place)]
        preview = cli("preview_transaction", revision=revision, edits=edits)
        assert mcp("preview_transaction", revision=revision, edits=edits) == preview
        assert preview["preview"] and preview["changed"] and preview["instance_id"] == INSTANCE
        assert read_project(path, mcp) == initial
        placed = mcp("edit_plugin_device", revision=revision, **place)
        assert placed["revision"] == revision + 1 and placed["instance_id"] == INSTANCE, placed
        placement = read_project(path, cli)
        assert placement["document"]["source"] == preview["source"]
        row = inspect_devices(cli, mcp, placed=True, parts=[])
        assert row["preset_version"] == unplaced["preset_version"], row
        revision = placed["revision"]
        rejected = mcp("edit_routing", success=False, revision=revision, track="legacy", kind="send",
                       action="add", target=f"keys:{INSTANCE}:4294967296", tap="pre")
        assert rejected["code"] == "invalid", rejected
        rejected = cli("set_instrument_parts", success=False, revision=revision, instance=INSTANCE,
                       parts=[*PARTS[:-1], dict(PARTS[-1], output=0)])
        assert rejected["code"] == "invalid", rejected
        rejected = mcp("set_instrument_parts", success=False, revision=revision - 1,
                       instance=INSTANCE, parts=PARTS)
        assert rejected["code"] == "conflict", rejected
        assert read_project(path, cli) == placement

        changes = [
            dict(action="add_instance", instance=dict(
                id=f"lane{i}", target=address, source="shape", start=0, length=2,
                transform={"id": f"range{i}", "from": 0, "to": 1},
            ))
            for i, address in enumerate(ADDRESSES)
        ]
        edits = [dict(op="set_instrument_parts", instance=INSTANCE, parts=PARTS),
                 dict(op="edit_curves", changes=changes)]
        preview = mcp("preview_transaction", revision=revision, edits=edits)
        assert preview["preview"] and preview["changed"] and preview["count"] == 2, preview
        assert read_project(path, cli) == placement
        result = cli("transaction", revision=revision, edits=edits)
        assert result["revision"] == revision + 1, result
        arranged = read_project(path, mcp)
        assert arranged["document"]["source"] == preview["source"]
        inspect_devices(cli, mcp, placed=True, parts=PARTS)
        inspect_routing(cli, mcp)
        inspect_curves(cli, mcp)
        check_history(path, cli, mcp, [initial, placement, arranged])
        inspect_clients(cli, mcp)
        saved = path.read_bytes()
        cli("save_package", revision=cli("source")["revision"])
        assert b"\r\n" in saved and b"\n" not in saved.replace(b"\r\n", b"")
        assert b"// offline state\r\n" in saved

    with session(package, vst3_dirs=[empty_plugins]) as (_, cli, mcp):
        restored = read_project(path, mcp)
        assert path.read_bytes() == saved
        assert not restored["status"]["can_undo"] and not restored["status"]["can_redo"]
        assert inspect_devices(cli, mcp, placed=True, parts=PARTS) == row
        inspect_routing(cli, mcp)
        inspect_curves(cli, mcp)
        inspect_clients(cli, mcp)
        for blob, data in blobs.items():
            assert (path.parent / blob).read_bytes() == data, blob
    print("PASS: offline VST2 placement, 16 shared parts, CLI/MCP history, and VST3/CLAP compatibility")


if __name__ == "__main__":
    if sys.platform != "win32" or platform.machine().lower() not in ("amd64", "x86_64"):
        raise SystemExit("This check requires Windows x64.")
    with tempfile.TemporaryDirectory(prefix="Velto offline VST2 ") as directory:
        verify(Path(directory).resolve())
