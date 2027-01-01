"""Summarize saved launch observations only. This tool never starts Velto.

Use a fresh, private, absolute VELTO_EDITOR_TIMELINE_DIR for each isolated
desktop/engine pair. Collection stops after 180 seconds or 512 rows per
process. Pass the directory once with --capture. Use --silent-log for saved
exact libtest logs from the existing silent editor benchmarks. Keep the same
--conditions label only for the same machine, profile, plug-in, preset,
protocol, load and interaction script. All input paths are caller-relative.

  python tools/editor_timeline.py --capture run1 --capture run2 --conditions lab1 --build before --output base.json
  python tools/editor_timeline.py --capture run3 --conditions lab1 --build after --baseline base.json --output current.json
"""

import argparse
from collections import Counter, defaultdict
import json
from pathlib import Path
from statistics import median

from silent_measurements import read_log


DESKTOP = set("""
    add_intent open_intent retry placement_queued job_queued inspect_queued
    start_queued start_accepted status_queued show_queued host_ready saved_host_ready
    editor_ready handoff failed cancelled stream_bytes upload_bytes sample_readback_bytes texture_submit first_frame
    input_queued later_frame
""".split())
ENGINE = {"host_create", "mapping_bytes", "process_spawn", "state_load", "state_bytes"}
CONTROL = {"open_grant", "reuse_grant", "open_dispatch"}
WORKER = {"binary_verify", "file_lock", "fingerprint", "state_receive", "state_verify", "create_instance",
          "create_with_state", "vendor_init", "preset_restore", "state_readback"}
OPEN = {"vendor_open", "frame_check", "mount"}
STAGES = {"desktop": DESKTOP, "engine": ENGINE | CONTROL, "worker": WORKER | OPEN}
SPANS = WORKER | OPEN | {"host_create", "process_spawn", "state_load", "texture_submit"}
PATHS = ("add", "saved_first_start", "reopen", "unclassified")
KEYS = {"role", "generation", "request", "slot", "stage", "at_ns", "duration_ns", "value", "ok"}
SECTIONS = ("observed_ns", "proxy_ns", "resources")
LIMIT = 2**64


def unique_object(pairs):
    result = dict(pairs)
    if len(result) != len(pairs):
        raise ValueError("Duplicate JSON field")
    return result


def validate(row):
    if not isinstance(row, dict) or row.keys() != KEYS:
        raise ValueError("Unexpected editor timeline schema")
    role, stage = row["role"], row["stage"]
    if stage == "truncated":
        raise ValueError("Capture reached its event limit, use a shorter recording")
    if stage not in STAGES.get(role, ()) or type(row["ok"]) is not bool:
        raise ValueError("Unexpected timeline stage, process or result")
    for key in ("generation", "request", "slot", "at_ns", "value"):
        if type(row[key]) is not int or not 0 <= row[key] < LIMIT:
            raise ValueError(f"Invalid unsigned {key}")
    duration = row["duration_ns"]
    if stage in SPANS:
        if type(duration) is not int or not 0 <= duration <= row["at_ns"]:
            raise ValueError("Invalid process-local duration")
    elif duration is not None or not row["ok"]:
        raise ValueError("Invalid point observation")
    if (row["request"] != 0) != (stage in DESKTOP | CONTROL | OPEN):
        raise ValueError("Missing or unexpected request ID")
    if role == "desktop" and row["generation"] != 0:
        raise ValueError("Unexpected desktop generation")


def distribution(samples):
    ordered = sorted(samples)
    n = len(ordered)
    return {"n": n, "median": median(ordered), "p95": ordered[(95 * n - 1) // 100],
            "p95_is_max_rank": n < 20}


def by_stage(rows):
    stages = {}
    for event in rows:
        if event["stage"] in stages:
            raise ValueError("Ambiguous stage in the same launch")
        stages[event["stage"]] = event
    return stages


def interval(target, name, first, last):
    if first is None or last is None:
        return
    # All callers select events from one file. Never subtract across roles,
    # workers, capture directories or launches, even if timestamps look close.
    if (any(first[k] != last[k] for k in ("role", "generation", "request"))
            or last["at_ns"] < first["at_ns"]):
        raise ValueError("Unordered or unrelated timing observations")
    target[name] = last["at_ns"] - first["at_ns"]


def desktop_times(events, measured, proxy, resources):
    first = {}
    for event in events:
        first.setdefault(event["stage"], event)
    intent = first.get("add_intent") or first.get("open_intent")
    if not intent or events[0] is not intent:
        raise ValueError("Missing initial editor intent")
    if any(a["at_ns"] > b["at_ns"] for a, b in zip(events, events[1:])):
        raise ValueError("Desktop launch time moved backwards")
    for after, before in (("later_frame", "input_queued"), ("input_queued", "first_frame"),
                          ("first_frame", "handoff"), ("handoff", "editor_ready"),
                          ("editor_ready", "show_queued"), ("start_accepted", "start_queued")):
        if after in first and (before not in first or first[before]["at_ns"] > first[after]["at_ns"]):
            raise ValueError(f"Missing or late {before}")
    queue = first.get("placement_queued") or first.get("inspect_queued")
    interval(measured, "intent_to_enqueue", intent, queue)
    interval(measured, "intent_to_job", intent, first.get("job_queued"))
    interval(measured, "intent_to_handoff", intent, first.get("handoff"))
    interval(measured, "show_to_ready", first.get("show_queued"), first.get("editor_ready"))
    interval(measured, "handoff_to_frame", first.get("handoff"), first.get("first_frame"))
    interval(measured, "frame_to_input", first.get("first_frame"), first.get("input_queued"))
    interval(proxy, "click_to_frame", intent, first.get("first_frame"))
    interval(proxy, "click_to_input", intent, first.get("input_queued"))
    interval(proxy, "input_to_changed_frame", first.get("input_queued"), first.get("later_frame"))
    if "texture_submit" in first and first["texture_submit"]["ok"]:
        measured["texture_submit"] = first["texture_submit"]["duration_ns"]
    counts = Counter(e["stage"] for e in events)
    if any(counts[key] > 1 for key in ("show_queued", "start_accepted", "handoff", "first_frame",
                                      "input_queued", "later_frame", "upload_bytes", "texture_submit")):
        raise ValueError("Repeated launch milestone")
    if counts["saved_host_ready"] + counts["host_ready"] > 1:
        raise ValueError("Ambiguous verified host identity")
    resources["requests"] = sum(n for key, n in counts.items()
                                if key.endswith("_queued") and key not in {"input_queued", "job_queued"})
    resources["streams"] = counts["stream_bytes"]
    for key in ("stream_bytes", "upload_bytes", "sample_readback_bytes"):
        if counts[key]:
            resources[key] = sum(e["value"] for e in events if e["stage"] == key)
    return first


def attempt(events, startup, grants, openings, handed_off, used):
    measured, proxy, resources = {}, {}, {}
    ui = desktop_times(events, measured, proxy, resources)
    ready = ui.get("host_ready") or ui.get("saved_host_ready")
    show = ui.get("show_queued")
    target = (ready["value"], ready["slot"]) if ready else None
    started = "start_accepted" in ui
    path = "unclassified"
    if "add_intent" in ui:
        path = "add"
    elif started and "saved_host_ready" in ui:
        path = "saved_first_start"
    elif not started and target in handed_off and handed_off[target] <= events[0]["at_ns"]:
        path = "reopen"

    if started and target:
        generation, slot = target
        if generation in used:
            raise ValueError("Host creation attributed to multiple starts")
        used.add(generation)
        interval(measured, "start_to_host_ready", ui.get("start_queued"), ready)
        for event in startup[generation]:
            stage = event["stage"]
            if stage not in {"host_create", "process_spawn", "mapping_bytes", "state_readback"}:
                if event["slot"] != slot:
                    continue
            if not event["ok"]:
                continue
            if stage == "process_spawn":
                # A timed-out speculative process and its cold replacement
                # are two real creations, not a single latency observation.
                resources["processes_spawned"] = resources.get("processes_spawned", 0) + 1
                measured[stage] = measured.get(stage, 0) + event["duration_ns"]
            elif stage in SPANS:
                measured[stage] = event["duration_ns"]
            else:
                resources[stage] = event["value"]
        if "binary_verify" in measured:
            resources["verified_binaries"] = 1
        if "create_instance" in measured or "create_with_state" in measured:
            resources["instances_created"] = 1

    if target and show:
        generation, slot = target
        key = (generation, show["value"])
        control = by_stage(grants.get(key, []))
        grant = control.get("open_grant") or control.get("reuse_grant")
        dispatch = control.get("open_dispatch")
        if dispatch and grant:
            if dispatch["slot"] != slot or {"open_grant", "reuse_grant"} <= control.keys():
                raise ValueError("Mismatched or ambiguous approved editor slot")
            interval(measured, "grant_to_dispatch", grant, dispatch)
            # Embed ticket and private worker sequence live in different
            # namespaces. Only a matching engine dispatch can connect them.
            worker = by_stage(openings.get((generation, slot, dispatch["value"]), []))
            for stage, event in worker.items():
                if event["ok"]:
                    measured[stage] = event["duration_ns"]
            if "mount" in measured:
                resources["streams_mounted"] = 1

    if "handoff" in ui and target and show:
        handed_off[target] = ui["handoff"]["at_ns"]
    if "failed" in ui:
        outcome = "failed"
    elif "cancelled" in ui:
        outcome = "cancelled"
    elif "handoff" in ui:
        outcome = "handed_off"
    else:
        outcome = "incomplete"
    return {"path": path, "outcome": outcome, "retry": "retry" in ui,
            "observed_ns": measured, "proxy_ns": proxy, "resources": resources}


def capture(files, failures):
    """Every inner list is one complete process file with its own origin."""
    processes = set()
    desktop, startup, grants, openings = (defaultdict(list) for _ in range(4))
    for rows in files:
        if not 1 <= len(rows) <= 512:
            raise ValueError("Empty or truncated process capture")
        for row in rows:
            validate(row)
        roles = {row["role"] for row in rows}
        generations = {row["generation"] for row in rows}
        role = rows[0]["role"]
        identity = (role, rows[0]["generation"] if role == "worker" else None)
        if len(roles) != 1 or (role == "worker" and len(generations) != 1) or identity in processes:
            raise ValueError("Expected one desktop, one engine and one worker per generation")
        processes.add(identity)
        for event in rows:
            generation, request = event["generation"], event["request"]
            stage = event["stage"]
            if not event["ok"]:
                failures[stage] += 1
            if role == "desktop":
                desktop[request].append(event)
            elif stage in CONTROL:
                grants[generation, request].append(event)
            elif stage in OPEN:
                openings[generation, event["slot"], request].append(event)
            else:
                startup[generation].append(event)
    if not desktop:
        raise ValueError("Missing desktop intent file")
    for group in startup.values():
        seen = Counter()
        for event in group:
            key = event["slot"], event["stage"]
            seen[key] += 1
            if seen[key] > (2 if event["stage"] == "process_spawn" else 1):
                raise ValueError("Repeated startup observation")
    handed_off, used, tickets = {}, set(), set()
    attempts = []
    for events in sorted(desktop.values(), key=lambda rows: rows[0]["at_ns"]):
        if sum(e["stage"] in {"add_intent", "open_intent"} for e in events) != 1:
            raise ValueError("Repeated or missing editor intent")
        for e in events:
            if e["stage"] == "show_queued":
                if e["value"] == 0 or e["value"] in tickets:
                    raise ValueError("Missing or reused embedded editor ticket")
                tickets.add(e["value"])
        attempts.append(attempt(events, startup, grants, openings, handed_off, used))
    return attempts


def summarize(path, attempts):
    group = [a for a in attempts if a["path"] == path]
    outcomes = Counter(a["outcome"] for a in group)
    result = {"attempts": len(group), "retries": sum(a["retry"] for a in group),
              **{key: outcomes[key] for key in ("failed", "cancelled", "handed_off", "incomplete")}}
    expected = OPEN | {"grant_to_dispatch", "intent_to_enqueue", "show_to_ready",
                       "intent_to_handoff", "handoff_to_frame", "frame_to_input",
                       "input_to_changed_frame", "stream_bytes", "upload_bytes", "texture_submit"}
    if path in {"add", "saved_first_start"}:
        expected |= {"host_create", "process_spawn", "mapping_bytes", "file_lock",
                     "binary_verify", "fingerprint", "vendor_init", "state_readback"}
    if path == "saved_first_start":
        expected |= {"state_load", "state_bytes", "state_receive", "state_verify", "preset_restore"}
    missing = {}
    for key in sorted(expected):
        absent = sum(all(key not in a[s] for s in SECTIONS) for a in group)
        if absent:
            missing[key] = absent
    result["missing_count"] = missing
    for section in SECTIONS:
        values = defaultdict(list)
        for row in group:
            for key, value in row[section].items():
                values[key].append(value)
        result[section] = {key: distribution(series) for key, series in sorted(values.items())}
    return result


def collect(directories, logs, build, conditions):
    attempts, seen, failures = [], set(), Counter()
    proxies, fixtures = defaultdict(list), defaultdict(list)

    def read(path):
        info = path.stat()
        key = info.st_dev, info.st_ino
        if key in seen:
            raise ValueError("Repeated measurement file")
        seen.add(key)
        return path.read_text(encoding="utf-8-sig")

    for directory in directories:
        files = []
        for path in sorted(directory.glob("editor-timeline-*.jsonl")):
            files.append([json.loads(line, object_pairs_hook=unique_object)
                          for line in read(path).splitlines()])
        attempts.extend(capture(files, failures))
    for log in logs:
        source, cases = read_log(read(log))
        if not source.startswith("editor_launch/"):
            raise ValueError("Expected an editor benchmark log")
        target = proxies if source == "editor_launch/virtual_clock" else fixtures
        for key, row in cases.items():
            target[f"{source}/{key}"].extend(row["batch_ns"])
    if not seen or not build.strip() or not conditions.strip():
        raise ValueError("Supply measurements, a build ID and comparable conditions")
    return {
        "version": 1, "build": build, "conditions": conditions, "captures": len(directories),
        "paths": {path: summarize(path, attempts) for path in PATHS},
        "missing_paths": [path for path in PATHS[:3] if not any(a["path"] == path for a in attempts)],
        "all_span_failures": dict(failures),
        "virtual_proxy_ns": {k: distribution(v) for k, v in proxies.items()},
        "silent_fixture_ns": {k: distribution(v) for k, v in fixtures.items()},
        "unobserved": ["physical_click", "screen_present", "vendor_consumed_input",
                       "causal_visual_response", "exclusive_vendor_cpu", "process_rss", "gpu_memory"],
        "method": {
            "timing": "Process-local monotonic intervals only. Nested and concurrent spans overlap.",
            "velto_scope": "Dispatch, spawn, file checks, transport and texture submission include "
                           "system calls and waiting. State receive includes any pipe wait.",
            "vendor_boundary": ["vendor_init", "create_instance", "create_with_state",
                                "preset_restore", "vendor_open", "state_readback"],
            "vendor_scope": "Calls include Velto adapter work. Combined calls cannot isolate restoration.",
            "desktop": "Intent starts at a confirmed launch gesture. First frame is the final visible "
                       "interactive texture pass. Input means a successfully enqueued action. "
                       "A later changed frame could be unrelated. Input delay includes human time.",
            "resources": "Stream bytes count requested BGRA payload. Upload bytes and submit time "
                         "cover the first texture update. Shared GPU copies use zero CPU mailbox "
                         "bytes and a separate four-byte validation readback. Process creation "
                         "sums successful speculative and cold spawns for one generation. "
                         "Mapping bytes cover the entire host group.",
            "coverage": "Partial attempts retain completed observations. Failed spans are excluded "
                        "from quantiles. Missing values are never imputed. p95 uses nearest rank.",
        },
    }


def compare(current, baseline):
    for key in ("version", "conditions", "method"):
        if current[key] != baseline[key]:
            raise ValueError(f"Incompatible baseline {key}")
    changes, lost = {}, []
    for path in PATHS:
        old, new = baseline["paths"][path], current["paths"][path]
        for key in ("attempts", "failed", "retries", "cancelled", "incomplete", "handed_off"):
            changes[f"{path}/{key}"] = new[key] - old[key]
        for section in SECTIONS:
            for name, before in old[section].items():
                label = f"{path}/{section}/{name}"
                if name not in new[section]:
                    lost.append(label)
                    continue
                after = new[section][name]
                changes[label] = {key: after[key] - before[key] for key in ("n", "median", "p95")}
    return {"baseline_build": baseline["build"], "current_minus_baseline": changes, "lost": lost}


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--capture", type=Path, action="append", default=[])
    parser.add_argument("--silent-log", type=Path, action="append", default=[])
    parser.add_argument("--build", required=True)
    parser.add_argument("--conditions", required=True)
    parser.add_argument("--baseline", type=Path)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args(argv)
    try:
        report = collect(args.capture, args.silent_log, args.build, args.conditions)
        if args.baseline:
            earlier = json.loads(args.baseline.read_text("utf-8-sig"), object_pairs_hook=unique_object)
            report["comparison"] = compare(report, earlier)
        encoded = json.dumps(report, indent=2, allow_nan=False)
        with args.output.open("x", encoding="utf-8") as output:
            output.write(encoded + "\n")
    except (OSError, ValueError, KeyError, TypeError, AttributeError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
