"""Start an isolated engine on a loopback port for command-line integration tests."""
from contextlib import contextmanager
from functools import cache
from hashlib import sha256
import json
import os
from pathlib import Path
from shutil import which
import socket
import subprocess
import time


ROOT = Path(__file__).resolve().parents[1]


def require_package(package):
    if package.suffix.lower() != ".veltopack":
        raise ValueError("Expected a .veltopack project")


def working_source(package):
    """Return the engine's private text path for file-watcher and edit assertions."""
    require_package(package)
    return package.with_name(package.name + ".workspace") / "files" / "project.velto"


def package_fixture(path, source, *, members=None):
    """Create a disposable copy-mode v1 package (engine/src/package.rs), exclusively."""
    require_package(path)
    files = {"project.velto": source}
    if members:
        if "project.velto" in members:
            raise ValueError("Duplicate project source")
        files.update(members)
    ordered = sorted(files.items())
    header = json.dumps({
        "version": 1, "media_mode": "copy",
        "files": [{"path": name, "bytes": len(data)} for name, data in ordered],
    }, ensure_ascii=False, separators=(",", ":")).encode()
    prefix = b"VELTOPK\0" + len(header).to_bytes(4, "little") + header
    digest = sha256(prefix)
    with path.open("xb") as output:
        output.write(prefix)
        for _, data in ordered:
            output.write(data)
            digest.update(sha256(data).digest())
        output.write(digest.digest())
    return path


def package_members(path):
    """Read small test archives in memory, without extracting untrusted paths."""
    require_package(path)
    data = path.read_bytes()
    if data[:8] != b"VELTOPK\0":
        raise ValueError("Expected a Velto package")
    offset = 12 + int.from_bytes(data[8:12], "little")
    header = json.loads(data[12:offset])
    if header["version"] != 1 or header["media_mode"] != "copy":
        raise ValueError("Expected a v1 copy-mode package")
    digest = sha256(data[:offset])
    files = {}
    for item in header["files"]:
        name, size = item["path"], item["bytes"]
        if name in files or type(size) is not int or size < 0 or offset + size > len(data) - 32:
            raise ValueError("Invalid package member")
        files[name] = data[offset:offset + size]
        digest.update(sha256(files[name]).digest())
        offset += size
    if data[offset:] != digest.digest() or "project.velto" not in files or list(files) != sorted(files):
        raise ValueError("Invalid package contents or checksum")
    return files


def debug_directory():
    """Use the launching workspace's Cargo configuration, even when invoked elsewhere."""
    configured = os.environ.get("CARGO_TARGET_DIR")
    if configured:
        target = ROOT / configured
    else:
        if which("cargo") is None:
            # Allow tests of the standalone Python tools on systems without Rust.
            return ROOT / "target" / "debug"
        data = subprocess.check_output(
            ["cargo", "metadata", "--offline", "--locked", "--no-deps", "--format-version=1"],
            cwd=ROOT, encoding="utf-8",
        )
        target = Path(json.loads(data)["target_directory"])
    return target.resolve() / os.environ.get("CARGO_BUILD_TARGET", "") / "debug"


BIN = debug_directory()
EXE = ".exe" if os.name == "nt" else ""
PACKAGE_BINS = {
    "velto-ui": "velto-gui",
    "velto-engine": "velto-engine",
    "velto": "velto-cli",
    "velto-manager": "velto-manager",
}


@cache
def test_programs(packages=tuple(PACKAGE_BINS)):
    """Return test executables by package, using this invocation's binary targets."""
    targets = {PACKAGE_BINS[package]: package for package in packages}
    result = subprocess.run(
        ["cargo", "test", "--locked", "--no-run", "--bins", "-j", "1",
         *(arg for package in packages for arg in ("-p", package)),
         "--message-format=json-render-diagnostics"],
        cwd=ROOT, stdout=subprocess.PIPE, encoding="utf-8", check=True,
    )
    programs = {}
    for line in result.stdout.splitlines():
        item = json.loads(line)
        if item["reason"] == "compiler-artifact" and item["profile"]["test"] and item["executable"]:
            target = item["target"]
            if "bin" in target["kind"] and target["name"] in targets:
                programs[targets[target["name"]]] = item["executable"]
    if missing := set(packages) - programs.keys():
        raise RuntimeError(f"Missing test programs: {sorted(missing)}")
    return programs


def run_case(package, name, *args, env=None, programs=None):
    if programs is None:
        programs = test_programs()
    result = subprocess.run(
        [programs[package], "--exact", name, "--nocapture", *args], cwd=ROOT,
        check=True, env=env, stdout=subprocess.PIPE, encoding="utf-8",
    )
    print(result.stdout, end="")
    if "1 passed" not in result.stdout:
        raise RuntimeError(f"Expected to run {name}")
    return result.stdout


@contextmanager
def session(path, *, actions=None, vst3_dirs=(), clap_dirs=(), vst2_dirs=(), media_dirs=()):
    path = Path(path).absolute()
    require_package(path)
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = str(probe.getsockname()[1])
    args = ["--port", port]
    client = [BIN / ("velto-cli" + EXE), *args]

    def cli(op, *, success=True, **fields):
        call = subprocess.run([*client, op, "-"], input=json.dumps(fields),
                              capture_output=True, encoding="utf-8", timeout=15)
        msg = json.loads(call.stdout)
        assert msg["ok"] == success == (call.returncode == 0), msg
        return msg["result"] if success else msg

    def rpc(method, **fields):
        req = dict(jsonrpc="2.0", id=1, method=method, params=fields)
        reply = subprocess.run([*client, "mcp"], input=json.dumps(req) + "\n", check=True,
                               capture_output=True, encoding="utf-8", timeout=15)
        return json.loads(reply.stdout)["result"]

    def mcp(op, *, success=True, **fields):
        result = rpc("tools/call", name=op, arguments=fields)
        msg = json.loads(result["content"][0]["text"])
        assert msg["ok"] == success == (not result["isError"]), msg
        return msg["result"] if success else msg

    grants = ["--actions", str(actions)] if actions is not None else []
    for option, folders in (("--vst3-dir", vst3_dirs), ("--clap-dir", clap_dirs),
                            ("--vst2-dir", vst2_dirs),
                            ("--media-dir", media_dirs)):
        for folder in folders:
            grants.extend((option, str(folder)))
    with subprocess.Popen([BIN / ("velto-engine" + EXE), path, *args, "--settings",
                           "prefs/settings.json", *grants], cwd=path.parent) as server:
        try:
            deadline = time.monotonic() + 20
            while True:
                assert server.poll() is None and time.monotonic() < deadline
                try:
                    with socket.create_connection(("127.0.0.1", int(port)), timeout=0.2):
                        break
                except OSError:
                    time.sleep(0.05)
            manifest = cli("describe")
            assert manifest["tools"] + manifest["extensions"] == rpc("tools/list")["tools"]
            if not path.samefile(cli("get")["package"]["path"]):
                raise RuntimeError("The isolated engine opened a different package")
            yield port, cli, mcp
        finally:
            server.kill()
