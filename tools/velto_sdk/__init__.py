"""Read an immutable Velto snapshot and propose work for the engine to validate.

The worker runs a trusted script once. Authorized event reads use the worker
pipes. A successful run returns a single batch for revision checking.
"""

import json
import sys
import time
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


def _read(method, params):
    request = dict(jsonrpc="2.0", id=2, method=method, params=params)
    wire = json.dumps(request, allow_nan=False, default=_snapshot_fields).encode()
    limit = 1024 * 1024 if method in ("curve/import", "curve/export", "curve/transform", "keyboard/keymaps") else 4096
    if len(wire) > limit:
        raise ValueError(f"Script query exceeds {limit} bytes")
    # Regular stdout is captured for logs during run().
    output = sys.__stdout__.buffer
    output.write(wire + b"\n")
    output.flush()
    response = json.loads(sys.stdin.buffer.readline())
    if "error" in response:
        raise ValueError(response["error"]["message"])
    return Snapshot(response["result"])


def _snapshot_fields(value):
    if isinstance(value, Snapshot):
        return dict(value)
    raise TypeError("Expected a JSON value or snapshot")


class Events(Snapshot):
    """Read live notifications independently of the immutable project snapshot."""

    __slots__ = ()

    def read(self, since=None, *, topics=None, exclude_origin=None, limit=32):
        if isinstance(topics, str):
            raise ValueError("Use a list of event topics")
        params = dict(since=self.cursor if since is None else since, limit=limit,
                      topics=topics, exclude_origin=exclude_origin)
        return _read("events/read", params)

    def subscribe(self, *, topics=None, since=None, exclude_origin=None, min_interval_ms=0):
        """Create a local cursor. Only poll() uses a read from this job's budget."""
        if type(min_interval_ms) is not int or not 0 <= min_interval_ms <= 60000:
            raise ValueError("Expected a poll interval from 0 to 60000 ms")
        if isinstance(topics, str):
            raise ValueError("Use a list of event topics")
        return EventSubscription(self, self.cursor if since is None else since,
                                 None if topics is None else tuple(topics),
                                 exclude_origin, min_interval_ms / 1000)


class EventSubscription:
    def __init__(self, events, cursor, topics, exclude, interval):
        self._events = events
        self.cursor = cursor
        self._topics = topics
        self._exclude = exclude
        self._interval = interval
        self._next = 0
        self._last = None

    def poll(self, limit=32):
        if self._events is None:
            raise RuntimeError("Subscription cancelled")
        if time.monotonic() < self._next:
            return Snapshot(dict(self._last, events=[], rate_limited=True))
        page = self._events.read(self.cursor, topics=self._topics,
                                 exclude_origin=self._exclude, limit=limit)
        self.cursor = page.cursor
        self._last = page
        self._next = time.monotonic() + self._interval
        return page

    def cancel(self):
        self._events = None
        self._last = None

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.cancel()


class Actions:
    """Enqueue a command. Results are unavailable during this script run."""

    __slots__ = ("_queue",)
    _ALL_TRACKS = object()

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

    def stop_sounds(self, track=_ALL_TRACKS):
        """Silence current sounds without moving the playhead. Omit track for all tracks."""
        if track is self._ALL_TRACKS:
            self.invoke("velto.stop_sounds")
        elif isinstance(track, str) and track:
            self.invoke("velto.stop_sounds", track=track)
        else:
            raise ValueError("Supply a track ID or omit track to silence all tracks.")

    def seek(self, beat):
        self.invoke("velto.seek", beat=beat)

    def select(self, track, clip=None):
        arguments = {"track": track}
        if clip is not None:
            arguments["clip"] = clip
        self.invoke("velto.select", **arguments)

    def collect_project(self, path, *, media_mode=None, preview_id=None):
        """Queue collection alone. Confirm a reviewed preview in a separate run.

        The engine supplies the invocation revision and checks all file grants.
        Omit media_mode for copy, or repeat the same mode on both calls.
        """
        arguments = {"path": path}
        if media_mode is not None:
            if media_mode not in ("copy", "symlink"):
                raise ValueError("Use copy or symlink for media_mode.")
            arguments["media_mode"] = media_mode
        if preview_id is not None:
            arguments["preview_id"] = preview_id
        self.invoke("velto.collect_project", **arguments)


class Keyboard(Snapshot):
    """Window state is read-only. Changes are validated together after run()."""

    __slots__ = ("_actions",)

    def __init__(self, fields, actions):
        super().__init__(fields)
        object.__setattr__(self, "_actions", actions)

    def get_keymaps(self, **query):
        """Read or preview local presets with ui.read. No command is executed."""
        return _read("keyboard/keymaps", query)

    def set_keymap(self, settings_version, action, **fields):
        """Queue one version-checked change with keyboard.write."""
        self._actions.invoke("velto.set_keymap", settings_version=settings_version,
                             change=dict(action=action, **fields))

    def activate_layer(self, layer):
        """Replace this window's stack. Use 'default' to clear it."""
        self._actions.invoke("keyboard.activate_layer", layer=layer)

    def create_layer(self, id, name=None, **options):
        """Add a named layer to local keyboard preferences."""
        self._actions.invoke("keyboard.create_layer", id=id, name=name if name is not None else id,
                             **options)

    def bind(self, layer, key, command, *, when="", args=None, **options):
        """Append a binding with optional id, physical, trigger, priority and label."""
        self._actions.invoke("keyboard.bind", layer=layer, key=key, command=command,
                             when=when, args={} if args is None else args, **options)


class Midi(Snapshot):
    """Submit timed input to internal tracks without waiting for a note to end."""

    __slots__ = ("_actions",)

    def __init__(self, fields, actions):
        super().__init__(fields)
        object.__setattr__(self, "_actions", actions)

    def play_note(self, note, duration_ms=250, *, velocity=100, channel=1,
                  target="selected_track", delay_ms=0, at_us=None):
        """Use a delay from submission or an engine clock timestamp in microseconds."""
        timing = {"delay_ms": delay_ms}
        if at_us is not None:
            if delay_ms:
                raise ValueError("Choose at_us or delay_ms")
            timing = {"at_us": at_us}
        self._actions.invoke("midi.play_note", note=note, duration_ms=duration_ms,
                             velocity=velocity, channel=channel, target=target, **timing)

    def cancel(self, schedule):
        """Cancel a pending or active note from an earlier run of this action."""
        self._actions.invoke("midi.cancel", schedule=schedule)

    def record(self, project_id, targets, events, *, beat, duration_us, overlap="merge",
               count_in_beats=0, loop_range=None):
        """Commit timed MIDI. Duration includes count-in. An optional loop uses project beats."""
        timing = {}
        if count_in_beats:
            timing["count_in_beats"] = count_in_beats
        if loop_range is not None:
            timing["loop_range"] = loop_range
        self._actions.invoke("midi.recording", action="commit", project_id=project_id,
                             targets=targets, events=events, beat=beat,
                             time_us=duration_us, overlap=overlap, **timing)


class UI(Snapshot):
    __slots__ = ("_actions",)

    def __init__(self, fields, actions):
        super().__init__(fields)
        object.__setattr__(self, "_actions", actions)

    def show_panel(self, panel):
        self._actions.invoke("ui.show_panel", panel=panel)

    def set_tool(self, tool):
        self._actions.invoke("ui.set_tool", tool=tool)

    def wrapper(self, view, *, instance=None):
        """Queue a view change for a running plug-in or close its wrapper.

        Requires actions.invoke, ui.write and windows.control. Native and
        standalone views require an editor already opened locally.
        """
        if view not in ("parameters", "native", "standalone", "close"):
            raise ValueError("Expected parameters, native, standalone or close.")
        arguments = {} if instance is None else {"instance": instance}
        self._actions.invoke(f"plugin.wrapper_{view}", **arguments)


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

    def edit_media(self, action, id, **fields):
        """Propose a reference edit. No access to the referenced file is required."""
        self.edit("edit_media", action=action, id=id, **fields)

    def edit_clip(self, track, action, *, clip=None, **fields):
        """Omit clip on add. Media accepts pitch_semitones, stretch_ratio and warp.

        On update, warp_edit targets a point by ID. Its seconds and source_seconds
        are local distances. Use beat and source_frame for absolute positions.
        """
        if clip is not None:
            fields["clip"] = clip
        self.edit("edit_clip", track=track, action=action, **fields)

    def set_parameter(self, address, value, *, record_at=None):
        fields = {} if record_at is None else {"record_at": record_at}
        self.edit("set_parameter", address=address, value=value, **fields)

    def edit_automation(self, address, action, **fields):
        self.edit("edit_automation", address=address, action=action, **fields)

    def edit_curves(self, changes):
        self.edit("edit_curves", changes=changes)

    def edit_track_group(self, action, id, **fields):
        """Create, update or delete a track group in the current transaction."""
        self.edit("edit_track", action="group", group={"action": action, "id": id, **fields})

    def set_track(self, track, **fields):
        self.edit("set_track", track=track, **fields)

    def set_key_map(self, track, key_map, *, instance=None):
        """Replace annotations in one scope. Use {"keys": []} to clear it."""
        fields = {} if instance is None else {"instance": instance}
        self.edit("set_key_map", track=track, map=key_map, **fields)

    def route(self, track, output):
        self.edit("edit_track", action="update", track=track, output=output)

    def set_instrument_parts(self, instance, parts):
        self.edit("set_instrument_parts", instance=instance, parts=parts)

    def edit_plugin_device(self, action, **fields):
        self.edit("edit_plugin_device", action=action, **fields)

    def edit_plugin_parameter(self, address, *, version, binding_id, change):
        self.edit("edit_plugin_parameter", address=address, version=version,
                  binding_id=binding_id, change=change)

    def edit_routing(self, track, kind, action, **fields):
        self.edit("edit_routing", track=track, kind=kind, action=action, **fields)


class Context(Snapshot):
    """One invocation's project, selection, transport, mixer, graph and events."""

    __slots__ = ("_edits", "_queue", "_logs", "_active", "actions", "ui", "keyboard", "midi")

    def __init__(self, fields):
        queue = []
        actions = Actions(queue)
        data = dict(fields)
        if isinstance(data.get("events"), dict):
            data["events"] = Events(data["events"])
        for name, adapter in (("ui", UI), ("keyboard", Keyboard), ("midi", Midi)):
            value = adapter(data.get(name) or {}, actions)
            if name in data:
                data[name] = value
            object.__setattr__(self, name, value)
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
        object.__setattr__(self, "actions", actions)
        object.__setattr__(self, "_edits", [])
        object.__setattr__(self, "_queue", queue)
        object.__setattr__(self, "_logs", [])
        object.__setattr__(self, "_active", False)

    def convert_time(self, **position):
        """Convert one position at the invocation revision. A media clip UID also
        accepts local_seconds, absolute source_seconds or a declared source_frame.
        """
        if "project" not in self:
            raise PermissionError("Time conversion requires project.read and a valid project.")
        return _read("time/convert", position)

    def get_parameter(self, address, *, beat=None):
        """Read a base or evaluated value at this invocation's project revision."""
        if "project" not in self:
            raise PermissionError("Parameter reads require project.read and a valid project.")
        return _read("parameter/get", {"address": address, "beat": beat})

    def sample_curve(self, address, **position):
        """Use beat for lanes, note_id for velocity or both for note expression."""
        if "project" not in self:
            raise PermissionError("Curve sampling requires project.read and a valid project.")
        return _read("curve/sample", {"address": address, **position})

    def list_resources(self, *, filter=None, offset=0, limit=100):
        """Read project resource metadata for this invocation's revision."""
        if "project" not in self:
            raise PermissionError("Listing resources requires project.read and a valid project.")
        return _read("resources/list", {"filter": filter, "offset": offset, "limit": limit})

    def read_media_peaks(self, clip_uid, start, end, columns, *, offset=0, limit=1024,
                         media_generation=None):
        """Read one page of prepared source extrema over [start, end) in project beats."""
        return _read("media/peaks", dict(revision=self.revision, clip_uid=clip_uid,
                                         start=start, end=end, columns=columns, offset=offset,
                                         limit=limit, media_generation=media_generation))

    def read_media_transients(self, clip_uid, threshold_dbfs, *, media_generation, offset_frames=0):
        """Read one page of source onsets using the clip's static direction."""
        if "media_generation" not in self:
            raise PermissionError("Onset reads require project.read, media.read and files.read.")
        return _read("media/transients", dict(revision=self.revision, clip_uid=clip_uid,
                                              threshold_dbfs=threshold_dbfs,
                                              media_generation=media_generation,
                                              offset_frames=offset_frames))

    def preview_curve_transform(self, kind, points, **options):
        """Quantize, resample or staircase native points without editing."""
        return _read("curve/transform", dict(kind=kind, points=points, **options))

    def preview_curve_import(self, input, *, options=None, targets=()):
        """Prepare one batch of changes for tx.edit_curves on this revision."""
        return _read("curve/import", dict(input=input, options=options or {}, targets=targets))

    def export_curve(self, source, format="preset", *, path=None, interval=None):
        """Return a text snapshot or queue one new file for successful job completion."""
        fields = dict(source=source, format=format, interval=interval)
        if path is None:
            return _read("curve/export", fields)
        self.actions.invoke("velto.export_curve", path=path, **fields)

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
