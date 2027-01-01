"""Collect and compare saved Velto timings offline. No workloads are launched.

Repeat --round with independent files from the same build and conditions.
Each round accepts benchmark.py or gui_benchmark.py JSON, and/or one UTF-8
log per exact libtest case (--format pretty --color never --show-output).
With logs, include a JSON context describing their actual capture, for example

  {"environment":{"os":"Windows 11","arch":"AMD64","cpu":"i5-13400",
    "logical_cpus":16,"rustc":"rustc 1.100.1","profile":"test"},
   "run":{"commit":"abc1234","dirty":false,"conditions":"lab1 idle, AC"},
   "fixture":"editor and Mixer fixtures v1, default features"}

Use the same fixture identifier only for identical workloads and build options.
The context can be shared across rounds. Use --conditions to supply missing
load notes for benchmark.py. Paths are relative to the caller.

  python tools/silent_baseline.py --round ctx.json a.log --round ctx.json b.log --output base.json
  python tools/silent_baseline.py --round v2.json c.log --round v2.json d.log --baseline base.json --regression-pct 10 --output current.json

Times are observations of named fixture stages. Virtual clock values are
proxies. For stages already summarized by Rust, the distribution is over
those summaries. Prefer at least 20 observations for nearest-rank p95.
Exit codes are 0 for success, 1 for regressions or lost coverage, 2 for errors.
"""

import argparse
import hashlib
import json
import math
from pathlib import Path

import benchmark
from silent_measurements import TESTS, read_log


UNITS = {"engine": "ns/op", "gui": "ns/frame"}
LOG_TESTS = {source: name for name, (source, _, _) in TESTS.items()}
VERSION = 1


def unique_object(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError(f"Duplicate JSON field {key}")
        result[key] = value
    return result


def load(path):
    data = json.loads(path.read_text("utf-8-sig"), object_pairs_hook=unique_object)
    if not isinstance(data, dict):
        raise ValueError(f"Expected a JSON object in {path}")
    return data


def label(value, field):
    if not isinstance(value, str) or value.strip().lower() in ("", "unknown", "unspecified"):
        raise ValueError(f"Specify {field} for matching runs")
    return value


def require_same(first, second, field):
    if type(first) is not type(second) or first != second:
        raise ValueError(f"Mismatched {field}")


def benchmark_source(data):
    method = data["method"]
    unit = method["unit"]
    if unit not in UNITS.values():
        raise ValueError(f"Invalid benchmark unit {unit}")
    source = "gui" if unit == "ns/frame" else "engine"
    profile = "test" if source == "gui" else "release"
    require_same(data["environment"]["profile"], profile, f"{source} profile or unit")
    if (method["version"] != 1 or not method["driver_sha256"]
            or type(method["samples"]) is not int or method["samples"] < 20
            or type(method["warmups"]) is not int or method["warmups"] < 1
            or not data["cases"] or not isinstance(data["cases"], dict)):
        raise ValueError(f"Expected a complete {source} timing report")
    return source


def provenance(data):
    machine = data["environment"].copy()
    profile = label(machine.pop("profile"), "profile")
    for field in ("os", "arch", "cpu", "rustc"):
        label(machine[field], field)
    if type(machine["logical_cpus"]) is not int or machine["logical_cpus"] < 1:
        raise ValueError("Invalid logical CPU count")
    build = data["run"]
    revision = {"commit": label(build["commit"], "commit"), "dirty": build["dirty"]}
    if type(revision["dirty"]) is not bool:
        raise ValueError("Expected a Boolean dirty flag")
    return machine, profile, revision


def read_round(paths, conditions, seen):
    """Check provenance within a round, including separate engine and UI profiles."""
    environment = run = context = None
    methods, groups = {}, {}
    for path in paths:
        if path.suffix.lower() == ".json":
            data = load(path)
            machine, profile, revision = provenance(data)
            if environment is not None:
                require_same(environment, machine, "environment within round")
                require_same(run, revision, "revision within round")
            environment, run = machine, revision
            if "conditions" in data["run"]:
                if conditions is not None:
                    require_same(conditions, data["run"]["conditions"], "conditions within round")
                conditions = data["run"]["conditions"]
            if "fixture" in data:
                if context or "cases" in data:
                    raise ValueError("Expected one separate context for test logs")
                context = {"profile": profile, "fixture": label(data["fixture"], "fixture"),
                           "samples": 1, "unit": "ns"}
                continue
            source = benchmark_source(data)
            methods[source] = data["method"]
            cases = data["cases"]
            # Reformatting or copying a runner report must not add a round.
            # Log-only fixtures have no capture timestamp and can be deterministic.
            utc = label(data["run"]["utc"], "capture time")
            timings = {name: case["batch_ns"] for name, case in cases.items()}
            payload = json.dumps(timings, sort_keys=True).encode()
            capture = (source, utc, hashlib.sha256(payload).digest())
            if capture in seen:
                raise ValueError(f"Reused benchmark capture {path}")
            seen.add(capture)
        elif path.suffix.lower() in (".log", ".txt"):
            source, cases = read_log(path.read_text("utf-8-sig"))
        else:
            raise ValueError(f"Expected JSON or a captured log, got {path}")
        if source in groups:
            raise ValueError(f"Duplicate source {source} in round")
        info = path.stat()
        identity = (info.st_dev, info.st_ino)
        if identity in seen:
            raise ValueError(f"Reused measurement file {path}")
        seen.add(identity)
        groups[source] = cases

    logs = groups.keys() - methods.keys()
    if not groups or bool(logs) != bool(context):
        raise ValueError("Supply timings and one context JSON when importing logs")
    for source in sorted(logs):
        methods[source] = {**context, "test": LOG_TESTS[source]}
    environment["conditions"] = label(conditions, "conditions")
    rows = {}
    for source, cases in groups.items():
        for name, case in cases.items():
            row = {key: case[key] for key in ("batch", "batch_ns", "scale")}
            if not isinstance(row["scale"], dict):
                raise ValueError(f"Invalid workload for {name}")
            benchmark.summarize(row, methods[source]["samples"])
            rows[f"{source}/{name}"] = {
                "source": source, "unit": methods[source]["unit"],
                "kind": "proxy" if source == "editor_launch/virtual_clock" else "measured",
                **row,
            }
    return {"run": run, "environment": environment, "methods": methods, "cases": rows}


def compatible_rows(first, second, name):
    for key in ("source", "unit", "kind", "scale", "batch"):
        require_same(first[key], second[key], f"{key} for {name}")


def statistics(report, row):
    samples = report["rounds"] * report["methods"][row["source"]]["samples"]
    return benchmark.summarize(row, samples)


def collect(rounds, conditions=None):
    if len(rounds) < 2:
        raise ValueError("Supply at least two independent --round groups")
    seen = set()
    report = read_round(rounds[0], conditions, seen)
    rows = report["cases"]
    for number, paths in enumerate(rounds[1:], 2):
        current = read_round(paths, conditions, seen)
        for key in ("run", "environment", "methods"):
            require_same(report[key], current[key], f"{key} in round {number}")
        require_same(rows.keys(), current["cases"].keys(), f"cases in round {number}")
        for name, row in rows.items():
            other = current["cases"][name]
            compatible_rows(row, other, name)
            row["batch_ns"].extend(other["batch_ns"])

    # Keep raw values in round order. Every round contributes the same number
    # of observations per case, so a busy run cannot dominate by sample count.
    report.update(version=VERSION, rounds=len(rounds))
    for row in rows.values():
        row.update(statistics(report, row))
        row["p95_is_max_rank"] = len(row["batch_ns"]) < 20
    report["missing"] = sorted((UNITS.keys() | LOG_TESTS.keys()) - report["methods"].keys()) + [
        "editor_launch/native_click_to_interactive", "mixer/click_to_screen_present"]
    report["scope"] = ("Measured times cover only the named fixture stages. Virtual time is a "
                       "proxy. Summary inputs retain their own statistic and sample count.")
    return report


def compare(current, baseline, threshold):
    if not math.isfinite(threshold) or threshold < 0:
        raise ValueError("Expected a nonnegative finite regression percentage")
    for key in ("version", "rounds", "environment"):
        require_same(current[key], baseline[key], key)
    for source in current["methods"].keys() & baseline["methods"].keys():
        require_same(current["methods"][source], baseline["methods"][source],
                     f"method or unit for {source}")
    rows, old = current["cases"], baseline["cases"]
    if not old:
        raise ValueError("Empty baseline")
    deltas, regressions = {}, []
    for name in sorted(rows.keys() & old.keys()):
        compatible_rows(rows[name], old[name], name)
        before = statistics(baseline, old[name])
        after = statistics(current, rows[name])
        delta = {}
        for stat in ("median", "p95"):
            key = stat + "_ns"
            delta[stat + "_pct"] = (after[key] - before[key]) * 100 / before[key]
        worse = [key for key, change in delta.items() if change > threshold]
        if worse:
            regressions.append(name)
        deltas[name] = {"baseline": before, **delta, "regressed": worse}
    return {"baseline": baseline["run"], "regression_pct": threshold,
            "regressions": regressions, "missing": sorted(old.keys() - rows.keys()),
            "added": sorted(rows.keys() - old.keys()), "cases": deltas}


def display(report):
    comparison = report.get("comparison", {})
    print(f"{report['rounds']} rounds, {report['environment']['conditions']}")
    print(report["scope"])
    print("Kind       Median        p95    Unit      Case (* p95 is the maximum rank)")
    for name, row in sorted(report["cases"].items()):
        tail = "*" if row["p95_is_max_rank"] else " "
        line = (f"{row['kind']:8} {row['median_ns']:10.2f} {row['p95_ns']:10.2f}{tail} "
                f"{row['unit']:8} {name}")
        delta = comparison.get("cases", {}).get(name)
        if delta:
            line += f"  median {delta['median_pct']:+.2f}%  p95 {delta['p95_pct']:+.2f}%"
            if delta["regressed"]:
                line += "  REGRESSION"
        print(line)
    for name in report["missing"]:
        print("missing ", name)
    for name in comparison.get("missing", []):
        print("LOST    ", name)


def main(argv=None):
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter,
        epilog="Accepted exact test names for saved logs\n  " + "\n  ".join(TESTS))
    parser.add_argument("--round", action="append", type=Path, nargs="+", required=True, metavar="FILE")
    parser.add_argument("--conditions", help="Shared machine/load notes when absent in input")
    parser.add_argument("--baseline", type=Path, help="Earlier silent_baseline.py report")
    parser.add_argument("--regression-pct", type=float, default=0,
                        help="Flag increases above this percentage in either statistic (default 0)")
    parser.add_argument("--output", required=True, type=Path, help="New JSON file, never overwritten")
    args = parser.parse_args(argv)
    try:
        report = collect(args.round, args.conditions)
        failed = False
        if args.baseline:
            comparison = compare(report, load(args.baseline), args.regression_pct)
            report["comparison"] = comparison
            failed = bool(comparison["regressions"] or comparison["missing"])
        encoded = json.dumps(report, indent=2, allow_nan=False)
        args.output.parent.mkdir(parents=True, exist_ok=True)
        with args.output.open("x", encoding="utf-8") as output:
            output.write(encoded + "\n")
        display(report)
        return int(failed)
    except (OSError, KeyError, TypeError, ValueError, OverflowError, AttributeError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    raise SystemExit(main())
