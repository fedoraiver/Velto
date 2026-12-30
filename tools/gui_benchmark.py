"""Check synthetic egui frames and optionally measure studio CPU frame costs."""

import argparse
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys

import benchmark


ROOT = Path(__file__).resolve().parents[1]
BUILD = ROOT / "target/gui-benchmark"
DRIVER = ROOT / "ui/src/gui_benchmark.rs"
ACCEPTANCE = "gui_benchmark::acceptance::visual_acceptance"
TIMING = "gui_benchmark::frame_times"
GESTURES = ("arrangement/scroll", "piano/zoom", "arrangement/drag")
COUNTERS = ("shapes", "primitives", "vertices", "indices", "mesh_bytes",
            "textures", "texture_updates", "texture_bytes")


def build():
    # Keep both final and intermediate artifacts local even with a shared Cargo build-dir.
    result = subprocess.run(
        ["cargo", "test", "--offline", "--locked", "-j", "1", "-p", "velto-ui",
         "--bin", "velto-gui", "--no-run", "--target-dir", str(BUILD),
         "--message-format=json-render-diagnostics"],
        cwd=ROOT, env=dict(os.environ, CARGO_BUILD_BUILD_DIR=str(BUILD)),
        stdout=subprocess.PIPE, encoding="utf-8", check=True,
    )
    artifacts = [item for item in map(json.loads, result.stdout.splitlines())
                 if item["reason"] == "compiler-artifact" and item["profile"]["test"]
                 and item["executable"] and item["target"]["name"] == "velto-gui"
                 and Path(item["target"]["src_path"]) == ROOT / "ui/src/main.rs"]
    if len(artifacts) != 1:
        raise ValueError("Expected exactly one velto-gui test artifact from Cargo")
    item = artifacts[0]
    return item["executable"], item["profile"]


def experiment(binary, name, **env):
    result = subprocess.run(
        [binary, "--ignored", "--exact", name, "--test-threads=1", "--format", "pretty",
         "--color", "never", "--show-output"],
        cwd=ROOT, env=dict(os.environ, **env), stdout=subprocess.PIPE, encoding="utf-8",
    )
    lines = result.stdout.splitlines()
    tests = [line for line in lines if line.startswith("test ") and " ... " in line]
    rows = [line.removeprefix("VELTO_GUI ") for line in lines if line.startswith("VELTO_GUI ")]
    if result.returncode or tests != [f"test {name} ... ok"] or len(rows) != 1:
        raise ValueError(f"Expected one passing {name} and one report\n{result.stdout}")
    print(f"Passed {name}")
    return json.loads(rows[0])


def measurements(data, samples):
    frames = data["frames"]
    if frames.keys() != set(GESTURES):
        raise ValueError("Unexpected GUI workloads")
    cases, resources = {}, {}
    for gesture, rows in frames.items():
        for phase in ("ui", "tessellation"):
            row = {"scale": data["scale"], "batch": 1,
                   "batch_ns": [frame[f"{phase}_ns"] for frame in rows]}
            row.update(benchmark.summarize(row, samples))
            cases[f"{gesture}/{phase}"] = row
        resources[gesture] = {}
        for key in COUNTERS:
            values = [frame[key] for frame in rows]
            if any(type(n) is not int or n < 0 for n in values):
                raise ValueError(f"Invalid {key} in {gesture}")
            resources[gesture][key] = {"min": min(values), "max": max(values)}
    return cases, resources


def compare(report, baseline):
    comparison = benchmark.compare(report, baseline)
    snapshots, old = report["snapshots"], baseline["snapshots"]
    if snapshots.keys() != old.keys():
        raise ValueError("Baseline viewport cases differ")
    comparison["changed_snapshots"] = {
        name: sorted(k for k in frame.keys() | old[name].keys() if frame.get(k) != old[name].get(k))
        for name, frame in snapshots.items() if frame != old[name]
    }
    comparison["peak_delta"] = {
        name: {key: counts[key]["max"] - baseline["resources"][name][key]["max"]
               for key in COUNTERS}
        for name, counts in report["resources"].items()
    }
    return comparison


def pixel_issues(snapshots):
    """Check the selected labels, including the two intentionally shortened names."""
    issues = []
    for name, frame in snapshots.items():
        probes = frame["pixels"]["probes"]
        expected = set(frame.get("expected_elisions", []))
        optional = set(frame.get("optional_elisions", []))
        if (not probes or probes.keys() != frame["labels"].keys()
                or not (expected | optional) <= probes.keys()):
            issues.append(f"{name}: incomplete pixel probes")
        if not frame["glyphs_available"]:
            issues.append(f"{name}: missing glyphs")
        for label, probe in probes.items():
            if probe["clipped"] or (label not in optional and probe["elided"] != (label in expected)):
                issues.append(f"{name}: unexpected clipping or truncation of {label!r}")
            if not probe["ink_pixels"] or (probe["contrast_p95"] or 0) < 4.5:
                issues.append(f"{name}: missing or low-contrast text {label!r}")
    return issues


def display(report):
    missing = [name for name, frame in report["snapshots"].items() if not frame["glyphs_available"]]
    if missing:
        print(f"Warning: incomplete font coverage in {', '.join(missing)}", file=sys.stderr)
    print(f"{len(report['snapshots'])} synthetic viewport snapshots")
    if report["cases"]:
        print("CPU time per frame in ms (test profile, GPU time unmeasured)")
        changes = "   median %     p95 %" if "comparison" in report else ""
        print(f"{'Case':<34} {'Median':>9} {'p95':>9}{changes}")
        for name, row in report["cases"].items():
            if "comparison" in report:
                delta = report["comparison"]["cases"][name]
                changes = f" {delta['median_pct']:+10.2f} {delta['p95_pct']:+9.2f}"
            print(f"{name:<34} {row['median_ns']/1e6:9.3f} {row['p95_ns']/1e6:9.3f}{changes}")
        for name, counts in report["resources"].items():
            peaks = ", ".join(f"{key}={counts[key]['max']}" for key in
                              ("primitives", "vertices", "mesh_bytes", "texture_bytes"))
            print(f"{name} peaks: {peaks}")
    if "comparison" in report:
        print("Changed snapshot fields:", report["comparison"]["changed_snapshots"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check-only", action="store_true", help="Skip frame timing")
    parser.add_argument("--pixels", action="store_true",
                        help="Check offscreen wgpu pixels and save PNGs beside the report")
    parser.add_argument("--warmups", type=int, default=10)
    parser.add_argument("--samples", type=int, default=51)
    parser.add_argument("--conditions", default="unspecified", help="Machine load and run notes")
    parser.add_argument("--baseline", type=Path, help="Compare a previous report in the same mode")
    parser.add_argument("--output", type=Path, help="Write a JSON report")
    args = parser.parse_args()
    if not args.check_only and (args.warmups < 1 or args.samples < 20):
        parser.error("Use at least one warmup and 20 samples for p95")
    output = args.output or ROOT / "target" / (
        "gui-acceptance.json" if args.check_only else "gui-benchmark.json")
    if args.baseline and output.exists() and output.samefile(args.baseline):
        parser.error("Choose an output separate from the baseline")
    baseline = json.loads(args.baseline.read_text("utf-8")) if args.baseline else None
    binary, profile = build()
    driver = [DRIVER, DRIVER.with_suffix("") / "acceptance.rs"]
    pixel_dir = output.resolve().with_name(output.stem + "-pixels")
    if args.pixels:
        driver.append(DRIVER.with_suffix("") / "pixels.rs")
    method = {
        "version": 1, "unit": "ns/frame", "input_hz": 60, "gpu_measured": False,
        "driver_sha256": [hashlib.sha256(p.read_text("utf-8").encode()).hexdigest() for p in driver],
        "warmups": 0 if args.check_only else args.warmups,
        "samples": 0 if args.check_only else args.samples,
        "profile": profile,
    }
    report = {
        "method": method,
        "run": {
            "utc": datetime.now(timezone.utc).isoformat(timespec="seconds"),
            "commit": benchmark.run("git", "rev-parse", "HEAD"),
            "dirty": bool(benchmark.run("git", "status", "--porcelain")),
            "conditions": args.conditions,
        },
        "environment": {**benchmark.environment(), "profile": "test"},
        "snapshots": experiment(binary, ACCEPTANCE,
                                VELTO_GUI_PIXELS=str(pixel_dir) if args.pixels else ""),
        "cases": {}, "resources": {},
    }
    if args.pixels:
        method["pixel_renderer"] = "egui-wgpu/predictable"
        for name, frame in report["snapshots"].items():
            image = (pixel_dir / (name + ".png")).read_bytes()
            frame["png_sha256"] = hashlib.sha256(image).hexdigest()
        print(f"Saved offscreen PNGs in {pixel_dir}")
    if not args.check_only:
        data = experiment(binary, TIMING, VELTO_GUI_WARMUPS=str(args.warmups),
                          VELTO_GUI_SAMPLES=str(args.samples))
        report["cases"], report["resources"] = measurements(data, args.samples)
    if baseline is not None:
        report["comparison"] = compare(report, baseline)
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    display(report)
    print(f"Saved {output}")
    if args.pixels and (issues := pixel_issues(report["snapshots"])):
        raise ValueError("\n".join(issues))


if __name__ == "__main__":
    try:
        main()
    except (OSError, subprocess.CalledProcessError, KeyError, ValueError, TypeError) as error:
        sys.exit(f"GUI benchmark failed: {error}")
