"""Read an immutable Velto snapshot and propose work for the engine to validate.

The worker runs a trusted script once. No SDK method opens a project or connects
to the engine. A successful run returns a single batch for revision checking.
"""

from collections.abc import Mapping
from contextlib import contextmanager
from types import MappingProxyType

MAX_EDITS = 4096
MAX_ACTIONS = 64
MAX_LOG_LINES = 64
MAX_LOG_CHARS = 512


def _freeze(value):
    if isinstance(value, dict):
        return Snapshot(value)
    if isinstance(value, list):
        return tuple(_freeze(item) for item in value)
    return value


class Snapshot(Mapping):
    """Read a field with dot or bracket notation. Arrays become tuples."""

    __slots__ = ("_values",)

    def __init__(self, fields):
        values = {k: _freeze(v) for k, v in fields.items()}
        object.__setattr__(self, "_values", MappingProxyType(values))

    def __getitem__(self, key):
        return self._values[key]

    def __iter__(self):
        return iter(self._values)

    def __len__(self):
        return len(self._values)

    def __getattr__(self, name):
        try:
            return self[name]
        except KeyError:
            raise AttributeError(name) from None

    def __setattr__(self, name, value):
        raise AttributeError("Snapshots are read-only. Use ctx.transaction() for edits.")

    def __delattr__(self, name):
        raise AttributeError("Snapshots are read-only.")


class Actions:
    """Enqueue a command. Results are unavailable during this script run."""

    __slots__ = ("_queue",)

    def __init__(self, queue):
        self._queue = queue

    def invoke(self, action_id, **arguments):
        if not isinstance(action_id, str) or not action_id.strip():
            raise ValueError("Expected an action ID")
        if len(self._queue) >= MAX_ACTIONS:
            raise ValueError("Too many actions in one script run")
        self._queue.append({"id": action_id, "arguments": arguments})

    def play(self):
        self.invoke("velto.play")

    def pause(self):
        self.invoke("velto.pause")

    def stop(self):
        self.invoke("velto.stop")

    def seek(self, beat):
        self.invoke("velto.seek", beat=beat)

    def select(self, track, clip=None):
        arguments = {"track": track}
        if clip is not None:
            arguments["clip"] = clip
        self.invoke("velto.select", **arguments)


class UI(Snapshot):
    __slots__ = ("_actions",)

    def __init__(self, fields, actions):
        super().__init__(fields)
        object.__setattr__(self, "_actions", actions)

    def show_panel(self, panel):
        self._actions.invoke("ui.show_panel", panel=panel)

    def set_tool(self, tool):
        self._actions.invoke("ui.set_tool", tool=tool)


class Transaction:
    """An edit builder that is valid only inside its with block."""

    __slots__ = ("_edits", "_open")

    def __init__(self, edits):
        self._edits = edits
        self._open = True

    def edit(self, op, **fields):
        if not self._open:
            raise RuntimeError("The transaction has already closed.")
        if len(self._edits) >= MAX_EDITS:
            raise ValueError("Too many edits in one script run")
        self._edits.append({"op": op, **fields})

    def update_note(self, note, **fields):
        self.edit("edit_note", action="update", track=note["track"],
                  clip=note["clip"], note_id=note["id"], **fields)

    def delete_note(self, note):
        self.edit("edit_note", action="delete", track=note["track"],
                  clip=note["clip"], note_id=note["id"])

    def add_note(self, track, clip, *, start, midi, length=1, velocity=96):
        self.edit("edit_note", action="add", track=track, clip=clip, start=start,
                  midi=midi, length=length, velocity=velocity)

    def set_track(self, track, **fields):
        self.edit("set_track", track=track, **fields)

    def route(self, track, output):
        self.edit("edit_track", action="update", track=track, output=output)


class Context(Snapshot):
    """One invocation's project, selection, transport, mixer, graph and events."""

    __slots__ = ("_edits", "_queue", "_logs", "_active", "actions", "ui")

    def __init__(self, fields):
        queue = []
        actions = Actions(queue)
        data = dict(fields)
        ui = UI(data.get("ui") or {}, actions)
        if "ui" in data:
            data["ui"] = ui
        if "mixer" not in data and ("project" in data or "transport" in data):
            transport = data.get("transport") or {}
            project = data.get("project") or {}
            data["mixer"] = {
                "master_gain": transport.get("master_gain"),
                "tracks": [
                    {k: t[k] for k in ("id", "name", "mute", "solo", "gain_db", "pan", "output")
                     if k in t} for t in (project.get("tracks") or [])
                ],
            }
        super().__init__(data)
        object.__setattr__(self, "ui", ui)
        object.__setattr__(self, "actions", actions)
        object.__setattr__(self, "_edits", [])
        object.__setattr__(self, "_queue", queue)
        object.__setattr__(self, "_logs", [])
        object.__setattr__(self, "_active", False)

    @contextmanager
    def transaction(self, label="Script edits"):
        """Accumulate one batch. An exception rolls this block back."""
        if self._active:
            raise RuntimeError("Nested transactions are not supported.")
        if not isinstance(label, str) or not label.strip():
            raise ValueError("Expected a transaction label")
        count, queued = len(self._edits), len(self._queue)
        tx = Transaction(self._edits)
        object.__setattr__(self, "_active", True)
        try:
            yield tx
        except BaseException:
            del self._edits[count:]
            del self._queue[queued:]
            raise
        finally:
            tx._open = False
            object.__setattr__(self, "_active", False)

    def log(self, message):
        if len(self._logs) < MAX_LOG_LINES:
            self._logs.append(str(message)[:MAX_LOG_CHARS])

    def _response(self, result):
        if self._active:
            raise RuntimeError("An edit transaction is still open.")
        return {"edits": self._edits, "actions": self._queue,
                "logs": self._logs, "result": result}
