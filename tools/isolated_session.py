"""Start an isolated engine on a loopback port for command-line integration tests."""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import socket
import subprocess
import time


ROOT = Path(__file__).resolve().parents[1]
BIN = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")).resolve() / "debug"
EXE = ".exe" if os.name == "nt" else ""


@contextmanager
def session(path, *, actions=None):
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = str(probe.getsockname()[1])
    args = ["--port", port]
    client = [BIN / ("velto" + EXE), *args]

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

    def mcp(op, **fields):
        result = rpc("tools/call", name=op, arguments=fields)
        assert not result["isError"], result
        return json.loads(result["content"][0]["text"])["result"]

    grants = ["--actions", str(actions)] if actions is not None else []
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
            yield port, cli, mcp
        finally:
            server.kill()
