"""Read captured libtest output from the silent editor and Mixer fixtures."""

import re


LAYOUTS = {
    "five-direct": (5, 0),
    "dozens": (36, 0),
    "hundreds": (128, 0),
    "nested-buses": (78, 0),
    "dense-sends-and-keys": (56, 336),
    "mixed-folds": (102, 0),
}


def duration_ns(value):
    """Rust Duration's Debug format uses a variable unit and exact decimal digits."""
    match = re.fullmatch(r"([0-9]+)(?:\.([0-9]+))?(ns|µs|us|ms|s)", value)
    if not match:
        raise ValueError(f"Invalid duration or unit {value!r}")
    whole, fraction, unit = match.groups()
    places = {"ns": 0, "µs": 3, "us": 3, "ms": 6, "s": 9}[unit]
    if len(fraction or "") > places:
        raise ValueError(f"Sub-nanosecond precision in {value!r}")
    return int(whole + (fraction or "").ljust(places, "0"))


def fields(pattern, line):
    match = re.fullmatch(pattern, line)
    if not match:
        raise ValueError(f"Unexpected benchmark output {line!r}")
    return match.groups()


def observation(name, duration, **scale):
    return name, {"scale": scale, "batch": 1, "batch_ns": [duration_ns(duration)]}


def mixer(line):
    name, tracks, sends, click, press, following = fields(
        r"(\S+) tracks=(\d+) sends=(\d+) click_to_first_layout_ms=(\d+\.\d{3}) "
        r"press_to_frame_ms=(\d+\.\d{3}) next_frame_ms=(\d+\.\d{3})", line)
    if LAYOUTS.get(name) != (int(tracks), int(sends)):
        raise ValueError(f"Unexpected Mixer workload {name}")
    if duration_ns(press + "ms") < duration_ns(click + "ms"):
        raise ValueError(f"Invalid Mixer intervals for {name}")
    scale = {"tracks": int(tracks), "sends": int(sends)}
    yield observation(f"{name}/click_to_first_layout", click + "ms", **scale)
    yield observation(f"{name}/press_to_frame", press + "ms", **scale)
    yield observation(f"{name}/next_frame", following + "ms", **scale)


def virtual_clock(line):
    path, fixed, adaptive = fields(
        r"simulated (Reopen|Add|Cold) queue to measured view fixed=(.+) adaptive=(.+)", line)

    def elapsed(record, mode):
        start, opened, measured, reads = fields(
            r"Times \{ start: (?:None|Some\((\S+)\)), open: Some\((\S+)\), "
            r"measured: (\S+), full_host_reads: ([1-9]\d*), probes: [1-9]\d* \}", record)
        # Check the Rust fixture's invariants without pinning its polling schedule.
        reopen = path == "Reopen"
        if ((start is None) != reopen or (start and duration_ns(start) >= duration_ns(opened))
                or duration_ns(measured) - duration_ns(opened) < 30_000_000
                or (mode == "adaptive" and int(reads) != (1 if reopen else 2))):
            raise ValueError(f"Invalid virtual clock stages for {path}/{mode}")
        return measured

    before = elapsed(fixed, "fixed")
    after = elapsed(adaptive, "adaptive")
    if duration_ns(after) >= duration_ns(before):
        raise ValueError(f"Invalid virtual clock comparison for {path}")
    yield observation(f"{path}/fixed", before)
    yield observation(f"{path}/adaptive", after)


def interaction(line):
    values = fields(
        r"headless layout\+mailbox=(\S+) synthetic publish=(\S+) upload=(\S+) "
        r"release\+accepted press=(\S+) response=(\S+)", line)
    for name, value in zip(("layout_mailbox", "publish", "upload", "release_press", "response"), values):
        yield observation(name, value)


def startup(line):
    mode, stage, value = fields(
        r"synthetic 1 MiB (serial|overlap) (two checks|fixture init|state readback|total) "
        r"median=(\S+)", line)
    yield observation(f"{mode}/{stage.replace(' ', '_')}/median_of_11", value)


def status(line):
    op, size, median, tail = fields(
        r"silent status build \+ JSON (list_plugin_devices|list_plugin_editors) "
        r"bytes=([1-9]\d*) median=(\S+) p95=(\S+)", line)
    if duration_ns(median) > duration_ns(tail):
        raise ValueError(f"Invalid quantiles for {op}")
    yield observation(f"{op}/median_of_101", median, bytes=int(size))
    yield observation(f"{op}/p95_of_101", tail, bytes=int(size))


def worker(line):
    restore, rest = fields(r"silent restore=(true|false) (.+)", line)
    prefix = "restore" if restore == "true" else "empty"
    if rest.startswith("spawn+dispatch="):
        spawn, ready = fields(r"spawn\+dispatch=(\S+) init\+IPC=(\S+)", rest)
        yield observation(f"{prefix}/spawn_dispatch", spawn)
        yield observation(f"{prefix}/init_ipc", ready)
    else:
        reopen, view, placement, focus = fields(
            r"reopen=(true|false) view\+metrics=(\S+) placement=(\S+) focus=(\S+)", rest)
        prefix += "/reopen" if reopen == "true" else "/open"
        yield observation(f"{prefix}/view_metrics", view)
        yield observation(f"{prefix}/placement", placement)
        yield observation(f"{prefix}/focus", focus)


# Each parser accepts a closed set of distinct rows. Validate the whole set so
# truncated output cannot silently reduce the workload.
TESTS = {
    "panels::mixer::tests::arranged_cables::auto_arrange_click_to_first_layout_ms":
        ("mixer", mixer, 18),
    "plugin_launch::tests::timing::editor_launch_virtual_clock_benchmark":
        ("editor_launch/virtual_clock", virtual_clock, 6),
    "wrapper::texture::tests::interaction::editor_launch_first_frame_to_interactive_benchmark":
        ("editor_launch/headless", interaction, 5),
    "plugins::host::ipc::tests::launch::editor_launch_startup_benchmark":
        ("editor_launch/synthetic_1MiB", startup, 8),
    "session::plugin_editor::bindings::tests::editor_launch_status_benchmark":
        ("editor_launch/status", status, 4),
    "plugins::host::ipc::tests::launch::editor_launch_worker_benchmark":
        ("editor_launch/fixture_worker", worker, 16),
}


def read_log(text):
    """Require one passing exact test with captured output, as in gui_benchmark.py."""
    lines = [line.strip() for line in text.splitlines() if line.strip()]
    if (len(lines) < 8 or lines[0] != "running 1 test" or lines[2] != "successes:"
            or lines[-3] != "successes:" or not re.fullmatch(
                r"test result: ok\. 1 passed; 0 failed; 0 ignored; 0 measured; "
                r"\d+ filtered out; finished in \d+(?:\.\d+)?s", lines[-1])):
        raise ValueError("Expected exactly one passing test per log with --show-output")
    name, = fields(r"test (\S+) \.\.\. ok", lines[1])
    if name not in TESTS:
        raise ValueError(f"Unknown benchmark test {name}")
    if lines[3] != f"---- {name} stdout ----" or lines[-2] != name:
        raise ValueError(f"Mismatched captured output from {name}")
    source, parse, count = TESTS[name]
    cases = {}
    for line in lines[4:-3]:
        for key, row in parse(line):
            if key in cases:
                raise ValueError(f"Duplicate {source}/{key}")
            cases[key] = row
    if len(cases) != count:
        raise ValueError(f"Incomplete output from {name}")
    return source, cases
