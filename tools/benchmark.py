"""Measure Velto's non-audio operations and optionally compare a saved run."""

import argparse
from datetime import datetime, timezone
import hashlib
import json
import math
import os
from pathlib import Path
import platform
from statistics import median
import subprocess
import sys


ROOT = Path(__file__).resolve().parents[1]
DRIVER = ROOT / "engine/examples/benchmark.rs"


def run(*args):
    return subprocess.check_output(args, cwd=ROOT, text=True, encoding="utf-8").strip()


def environment():
    return {
        "os": platform.platform(),
        "arch": platform.machine(),
        "cpu": platform.processor() or "unknown",
        "logical_cpus": os.cpu_count(),
        "rustc": run("rustc", "-V"),
        "profile": "release",
    }


def summarize(row, samples):
    times = row["batch_ns"]
    batch = row["batch"]
    if (type(batch) is not int or batch < 1 or not isinstance(times, list)
            or len(times) != samples or any(type(t) is not int or t <= 0 for t in times)):
        raise ValueError("Expected positive batch sizes and elapsed times for every sample")
    return {
        "median_ns": median(times) / batch,
        "p95_ns": sorted(times)[math.ceil(0.95 * samples) - 1] / batch,
    }


def measure(warmups, samples):
    rows = {}
    output = run("cargo", "run", "--release", "--locked", "-p", "velto-engine",
                 "--example", "benchmark", "--", str(warmups), str(samples))
    for line in output.splitlines():
        row = json.loads(line)
        name = row.pop("name")
        if name in rows:
            raise ValueError(f"Duplicate benchmark {name}")
        row.update(summarize(row, samples))
        rows[name] = row
    if not rows:
        raise ValueError("No benchmark results")
    return rows


def compare(current, baseline):
    if baseline["method"] != current["method"]:
        raise ValueError("Baseline must use the same driver, units, warmups and sample count")
    if not isinstance(baseline["cases"], dict) or current["cases"].keys() != baseline["cases"].keys():
        raise ValueError("Baseline case names differ")
    changed = current["environment"] != baseline["environment"]
    if changed:
        print("Warning: baseline environment differs. Interpret deltas with care.", file=sys.stderr)
    deltas = {}
    for name, row in current["cases"].items():
        old = baseline["cases"][name]
        if old["scale"] != row["scale"] or old["batch"] != row["batch"]:
            raise ValueError(f"Baseline workload differs for {name}")
        reference = summarize(old, current["method"]["samples"])
        deltas[name] = {
            "baseline": reference,
            "median_pct": (row["median_ns"] / reference["median_ns"] - 1) * 100,
            "p95_pct": (row["p95_ns"] / reference["p95_ns"] - 1) * 100,
        }
    return {"run": baseline["run"], "environment": baseline["environment"],
            "environment_changed": changed, "cases": deltas}


def display(report):
    env, method = report["environment"], report["method"]
    print(f"{env['os']} | {env['cpu']} | {env['rustc']} | {env['profile']}")
    print(f"{method['warmups']} warmups, {method['samples']} samples per case, {method['unit']}")
    comparison = report.get("comparison")
    changes = "   median %     p95 %" if comparison else ""
    print(f"{'Case':<21} {'Median':>12} {'p95':>12}{changes}  Input")
    for name, row in report["cases"].items():
        scale = ", ".join(f"{k}={v}" for k, v in row["scale"].items())
        if row["batch"] > 1:
            scale += f", batch={row['batch']}"
        if comparison:
            delta = comparison["cases"][name]
            changes = f" {delta['median_pct']:+10.2f} {delta['p95_pct']:+9.2f}"
        print(f"{name:<21} {row['median_ns']:12.2f} {row['p95_ns']:12.2f}{changes}  {scale}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--warmups", type=int, default=10, help="Discarded samples per case (default 10)")
    parser.add_argument("--samples", type=int, default=51, help="Timed samples per case (default 51)")
    parser.add_argument("--baseline", type=Path, help="Previous JSON report for comparison")
    parser.add_argument("--output", type=Path, default=ROOT / "target/benchmark.json",
                        help="Write JSON report here (default target/benchmark.json)")
    args = parser.parse_args()
    if args.warmups < 1 or args.samples < 20:
        parser.error("Use at least one warmup and 20 samples for p95")
    if args.baseline and args.output.exists() and args.baseline.samefile(args.output):
        parser.error("Choose an output separate from the baseline")
    baseline = json.loads(args.baseline.read_text("utf-8")) if args.baseline else None
    method = {
        "version": 1,
        "driver_sha256": hashlib.sha256(DRIVER.read_text("utf-8").encode()).hexdigest(),
        "unit": "ns/op",
        "warmups": args.warmups,
        "samples": args.samples,
    }
    report = {
        "method": method,
        "run": {
            "utc": datetime.now(timezone.utc).isoformat(timespec="seconds"),
            "commit": run("git", "rev-parse", "HEAD"),
            "dirty": bool(run("git", "status", "--porcelain")),
        },
        "environment": environment(),
        "cases": measure(args.warmups, args.samples),
    }
    if args.baseline:
        report["comparison"] = compare(report, baseline)
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    display(report)
    print(f"Saved {args.output}")


if __name__ == "__main__":
    try:
        main()
    except (OSError, subprocess.CalledProcessError, KeyError, ValueError, TypeError) as error:
        sys.exit(f"Benchmark failed: {error}")
