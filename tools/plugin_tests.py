"""Verify format-specific discovery grants and offline device history via CLI and MCP."""
import hashlib
from pathlib import Path
import platform
import sys
import tempfile
import time

from isolated_session import package_fixture, session, working_source


SOURCE = (
    b'velto 1\r\ntitle "Silent"\r\ntempo 120\r\nmeter 4/4\r\nbars 1\r\n'
    b'track keys "Keys"\r\ninsert s 0\r\nend\r\nfinish\r\n'
)
CLASS_ID = 'org.example//Fixture "A"'


def fixtures(folder):
    # Minimal x64 header for the static reader. No executable code or factory.
    header = bytearray(96)
    header[:2] = b"MZ"
    header[60] = 64
    header[64:70] = b"PE\0\0\x64\x86"
    header[87:90] = bytes([0x20, 11, 2])
    folder.mkdir()
    for kind in ("clap", "vst3"):
        (folder / f"Test.{kind}").write_bytes(header)


def verify(root):
    package = package_fixture(root / "state.veltopack", SOURCE)
    project = working_source(package)
    folders = {"vst3": root / "VST [one]", "clap": root / "CLAP [two]"}
    for folder in folders.values():
        fixtures(folder)
    with session(package, vst3_dirs=[folders["vst3"]], clap_dirs=[folders["clap"]]) as (_, cli, mcp):
        initial = cli("get")["revision"]
        mcp("discover_plugins")
        deadline = time.monotonic() + 15
        while (catalog := cli("list_plugins"))["busy"]:
            if time.monotonic() >= deadline:
                raise TimeoutError("Discovery did not finish")
            time.sleep(0.05)
        modules = catalog["modules"]
        assert len(modules) == 2 and {m["format"] for m in modules} == set(folders), catalog
        for module in modules:
            kind = module["format"]
            assert Path(module["path"]).samefile(folders[kind] / f"Test.{kind}"), module
            assert not module["classes"], module
        assert cli("get")["revision"] == initial and project.read_bytes() == SOURCE
        print("PASS: static discovery is limited to the two approved format and directory pairs")

        mcp("edit_plugin_device", action="add", format="clap", new_instance="fx",
            track="keys", class_id=CLASS_ID, revision=initial, fingerprint="a" * 64)
        device, = cli("list_plugin_devices")["devices"]
        expected = "clap_" + hashlib.sha256(CLASS_ID.encode()).hexdigest()
        assert device["plugin_id"] == expected and device["class_id"] == CLASS_ID, device
        assert not device["load_authorized"]
        snapshot = project.read_bytes()
        cli("undo", revision=cli("get")["revision"])
        assert project.read_bytes() == SOURCE
        mcp("redo", revision=mcp("get")["revision"])
        assert project.read_bytes() == snapshot
        cli("save_package", revision=cli("source")["revision"])

    with session(package) as (_, cli, mcp):
        device, = mcp("list_plugin_devices")["devices"]
        assert device["format"] == "clap" and device["class_id"] == CLASS_ID, device
        assert device["plugin_id"] == expected and not device["load_authorized"]
        assert not cli("list_plugin_hosts")["hosts"]
        assert project.read_bytes() == snapshot
    print("PASS: CLI and MCP preserve identity through undo, redo and restart without load grants")


if __name__ == "__main__":
    if sys.platform != "win32" or platform.machine().lower() not in ("amd64", "x86_64"):
        raise SystemExit("This check requires Windows x64.")
    with tempfile.TemporaryDirectory(prefix="Velto public catalog ") as directory:
        verify(Path(directory).resolve())
