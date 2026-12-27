"""JSON-RPC entry point appended to the SDK by the Rust engine."""

import contextlib
import json
import sys


class _Capture:
    """Fold regular print calls into the same bounded log as ctx.log()."""

    def __init__(self, ctx):
        self.ctx = ctx
        self.pending = ""

    def write(self, text):
        if len(self.ctx._logs) < MAX_LOG_LINES:
            lines = text[:MAX_LOG_LINES * (MAX_LOG_CHARS + 1)].split("\n", MAX_LOG_LINES)
            for i, line in enumerate(lines):
                if i:
                    self.flush()
                self.pending = (self.pending + line[:MAX_LOG_CHARS])[:MAX_LOG_CHARS]
        return len(text)

    def flush(self):
        if self.pending:
            self.ctx.log(self.pending)
            self.pending = ""


def _json_value(value):
    if isinstance(value, Snapshot):
        return dict(value)
    raise TypeError(f"Expected a JSON result, got {type(value).__name__}")


def _invoke(request):
    if (request.get("jsonrpc") != "2.0" or request.get("id") != 1
            or request.get("method") != "actions/run"):
        raise ValueError("Invalid script invocation")
    params = request["params"]
    ctx = Context(params["context"])
    capture = _Capture(ctx)
    namespace = {"__name__": "velto_action"}
    with contextlib.redirect_stdout(capture), contextlib.redirect_stderr(capture):
        code = compile(params["source"], "<action>", "exec", dont_inherit=True)
        exec(code, namespace)
        run = namespace.get("run")
        if not callable(run):
            raise ValueError("Define run(ctx, **kwargs) in the action source.")
        result = run(ctx, **params["args"])
        capture.flush()
    return ctx._response(result)


def _main():
    # Trusted actions can import velto_sdk even with an empty working directory.
    sys.modules["velto_sdk"] = sys.modules[__name__]
    output = sys.stdout.buffer
    try:
        if sys.version_info < (3, 10):
            raise RuntimeError("Velto scripts require Python 3.10 or later.")
        result = _invoke(json.loads(sys.stdin.buffer.readline()))
        reply = json.dumps({"jsonrpc": "2.0", "id": 1, "result": result},
                           default=_json_value, allow_nan=False, ensure_ascii=False,
                           separators=(",", ":")).encode("utf-8")
        if len(reply) > 1024 * 1024:
            raise ValueError("Script response exceeds 1 MiB")
    except BaseException as exc:
        line = getattr(exc, "lineno", None)
        tb = exc.__traceback__
        while tb is not None:
            if tb.tb_frame.f_code.co_filename == "<action>":
                line = tb.tb_lineno
            tb = tb.tb_next
        where = f" on line {line}" if line else ""
        message = f"{type(exc).__name__}{where}: {exc}"[:1024]
        reply = json.dumps({"jsonrpc": "2.0", "id": 1,
                            "error": {"code": -32000, "message": message}}).encode("utf-8")
    output.write(reply + b"\n")
    output.flush()


if __name__ == "__main__":
    _main()
