"""Exercise control message lifetimes with two disposable Python echo workers."""

from contextlib import contextmanager
from multiprocessing import get_context
from struct import Struct
from time import monotonic_ns


# Probe-only framing. Sequence zero acknowledges startup, including after a restart.
TOKEN = Struct("<4sQQQ")
VERSION = b"VCT1"


class Gate:
    """One control request at a time for a private session endpoint."""

    def __init__(self, scope: int):
        self.scope = scope
        self.generation = 0
        self.sequence = 0
        self.ready = False
        self.pending = None
        self.deadline_ms = 0

    def start(self, now_ms: int, timeout_ms: int, *, approved: bool) -> bytes:
        if approved is not True:
            raise PermissionError("Starting a worker requires current approval.")
        if self.ready or self.pending is not None:
            raise RuntimeError("Invalidate the current generation before restarting.")
        if self.generation >= 2:
            raise RuntimeError("The probe allows only one restart.")
        return self._issue(self.generation + 1, 0, now_ms, timeout_ms)

    def probe(self, now_ms: int, timeout_ms: int) -> bytes:
        if not self.ready or self.pending is not None:
            raise RuntimeError("Expected an idle worker with an acknowledged startup.")
        return self._issue(self.generation, self.sequence + 1, now_ms, timeout_ms)

    def _issue(self, generation, sequence, now_ms, timeout_ms):
        if timeout_ms <= 0:
            raise ValueError("The timeout must be positive.")
        self.pending = TOKEN.pack(VERSION, self.scope, generation, sequence)
        self.generation, self.sequence = generation, sequence
        self.deadline_ms = now_ms + timeout_ms
        return self.pending

    def invalidate(self, generation: int):
        # A delayed exit notification may arrive after the next worker starts.
        if generation == self.generation:
            self.pending = None
            self.ready = False

    def observe(self, now_ms: int, reply: bytes | None = None) -> str:
        if self.pending is None:
            return "stale"
        if now_ms >= self.deadline_ms:
            self.invalidate(self.generation)
            return "timeout"
        if reply is None:
            return "pending"
        if len(reply) != TOKEN.size or not reply.startswith(VERSION):
            self.invalidate(self.generation)
            return "invalid"
        if reply != self.pending:
            return "stale"
        self.pending = None
        self.ready = True
        return "accepted"


def _echo(pipe, drop_probe):
    with pipe:
        try:
            while True:
                token = pipe.recv_bytes(TOKEN.size)
                if not drop_probe or TOKEN.unpack(token)[-1] == 0:
                    pipe.send_bytes(token)
        except EOFError:
            return


@contextmanager
def _worker(drop_probe):
    context = get_context("spawn")
    parent, child = context.Pipe()
    process = context.Process(target=_echo, args=(child, drop_probe), daemon=True)
    with parent, child:
        process.start()
        child.close()
        try:
            yield parent
        finally:
            parent.close()
            process.join(1)
            if process.is_alive():
                process.kill()
                process.join(2)
            process.close()


def _now_ms():
    return monotonic_ns() // 1_000_000


def _exchange(pipe, gate, request):
    """Blocking control-side I/O, only with the local echo worker."""
    try:
        pipe.send_bytes(request)
        while True:
            remaining = gate.deadline_ms - _now_ms()
            reply = None
            if remaining > 0 and pipe.poll(remaining / 1000):
                reply = pipe.recv_bytes(TOKEN.size)
            result = gate.observe(_now_ms(), reply)
            if result != "pending":
                return result
    except (EOFError, OSError):
        gate.invalidate(gate.generation)
        return "disconnected"


def run():
    gate = Gate(scope=1)
    startup = gate.start(_now_ms(), 10_000, approved=True)
    with _worker(drop_probe=True) as pipe:
        if _exchange(pipe, gate, startup) != "accepted":
            raise RuntimeError("The first worker failed to start.")
        old = gate.probe(_now_ms(), 50)
        if _exchange(pipe, gate, old) != "timeout" or gate.ready:
            raise RuntimeError("The missing reply did not invalidate the worker.")
    restart = gate.start(_now_ms(), 10_000, approved=True)
    with _worker(drop_probe=False) as pipe:
        if _exchange(pipe, gate, restart) != "accepted":
            raise RuntimeError("The replacement worker failed to start.")
        current = gate.probe(_now_ms(), 5_000)
        # Ask the replacement to echo the withheld token before the current one.
        if _exchange(pipe, gate, old) != "stale":
            raise RuntimeError("A previous generation completed the new request.")
        if _exchange(pipe, gate, current) != "accepted":
            raise RuntimeError("The current worker could not complete the request.")
    print("Control probe passed. Generation 1 timed out, stale reply rejected, generation 2 accepted.")


if __name__ == "__main__":
    run()
