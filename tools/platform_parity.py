"""Check the workflow inventory, run one native lane, or compare both reports."""

import argparse
from collections import Counter, defaultdict
import json
import os
from pathlib import Path
import platform
import re
import subprocess
import sys
import tempfile

import platform_parity_cases as cases


ROOT = Path(__file__).resolve().parents[1]
OUTSIDE_SUITE = ("Live applications, real devices, plug-ins, DSP, playback, renders, "
                 "native desktop interaction, installation and deployment")
HOSTS = {
    "windows-x64": ("Windows", "amd64", "x86_64-pc-windows-msvc"),
    "macos-arm64": ("Darwin", "arm64", "aarch64-apple-darwin"),
}
TARGETS = {
    "cli": "cli/src/main.rs",
    "engine": "engine/src/main.rs",
    "manager": "manager/src/main.rs",
    "local": "local/src/lib.rs",
    "protocol": "protocol/src/lib.rs",
    "sdk/rust": "sdk/rust/src/lib.rs",
    "ui": "ui/src/main.rs",
}
ENUMS = {
    "Command": ("engine/src/api.rs", cases.COMMAND),
    "Action": ("protocol/src/keyboard/actions.rs", cases.ACTION),
    "Panel": ("ui/src/layout.rs", cases.PANEL),
    "Target": ("protocol/src/mouse.rs", cases.MOUSE),
}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def check_set(label, expected, actual):
    want, got = Counter(expected), Counter(actual)
    require(want, f"{label}: empty selection")
    missing = sorted((want - got).elements())
    extra = sorted((got - want).elements())
    duplicates = sorted(k for k, n in (want | got).items() if n > 1)
    require(not (missing or extra or duplicates),
            f"{label}: missing {missing}, unexpected {extra}, duplicates {duplicates}")


def variants(source, name):
    """Read the four rustfmt enums. Reject unfamiliar syntax instead of dropping a row."""
    matches = re.findall(rf"^pub enum {name} \{{(.*?)^\}}", source, re.M | re.S)
    require(len(matches) == 1, f"Expected one enum {name}")
    body = re.sub(r'"(?:[^"\\]|\\.)*"|//[^\n]*', '', matches[0])
    # Descriptions may contain punctuation and the export schema has nested arrays.
    body = re.sub(r"#\[schemars\(.*?\)\]", "", body, flags=re.S)
    variant = re.compile(r"\s*(\w+)\s*(?:\([^()]*\)|\{[^{}]*\})?\s*,")
    names = []
    while body.strip():
        match = variant.match(body)
        require(match, f"Review {name} syntax near {body.strip()[:72]}")
        names.append(match[1])
        body = body[match.end():]
    return names


def manager_operations(source):
    match = re.search(r"pub fn is_operation\(op: &str\) -> bool \{\s*"
                      r"matches!\(\s*op,\s*(.*?)\s*\)\s*\}", source, re.S)
    require(match and re.fullmatch(r'"\w+"(?:\s*\|\s*"\w+")*', match[1]),
            "Review Manager operation syntax")
    return re.findall(r'"(\w+)"', match[1])


def keyboard_commands(source):
    match = re.search(r"pub const COMMANDS: &\[&str\] = &\[(.*?)\];", source, re.S)
    require(match and re.fullmatch(r'(\s*"[\w.]+"\s*,)+\s*', match[1]),
            "Review keyboard command syntax")
    return re.findall(r'"([\w.]+)"', match[1])


def coverage(label, names, groups):
    assigned = []
    for key, members in groups.items():
        require(key in cases.COMMON and members.split(), f"{label}: unknown or empty case {key}")
        assigned.extend(members.split())
    check_set(label, assigned, names)


def inventory(markdown):
    """The first three columns are shared. Each edition supplies its own evidence link."""
    rows = []
    lines = markdown.splitlines() + [""]
    for index, line in enumerate(lines):
        if not line.startswith("|") or line.startswith("| ---") or lines[index + 1].startswith("| ---"):
            continue
        fields = [part.strip() for part in line.strip("|").split("|")]
        require(len(fields) == 5 and all(fields), f"Incomplete parity row: {line}")
        key, task, state, _, evidence = fields
        require(key in cases.COMMON and re.fullmatch(r"MAC\d{2,}(?:/[A-Z]+\d+)?", task),
                f"Unknown check or task: {key} {task}")
        require(state in {"both", "shared", "gap", "vendor", "pending"},
                f"Unknown state for {key}: {state}")
        links = re.findall(r"\[[^\]]+\]\(([^)]+)\)", evidence)
        paths = [(ROOT / "docs" / link).resolve() for link in links]
        require(paths and all(path.is_relative_to(ROOT) and path.is_file() for path in paths),
                f"Missing evidence for {key} {task}")
        require(state != "pending" or "/" in task, f"Missing Windows task for {key}")
        rows.append((key, task, state))
    check_set("Workflow inventory", cases.COMMON.keys(),
              [key for key, _, state in rows if state != "pending"])
    check_set("Windows follow-ups", cases.FOLLOW_UPS,
              [task.split("/")[1] for _, task, _ in rows if "/" in task])
    return rows


def plan(lane):
    tests = defaultdict(list)
    require(cases.NATIVE[lane] and cases.NATIVE[lane].keys() <= cases.COMMON.keys(),
            f"Missing or unknown native case for {lane}")
    for selector in [*cases.COMMON.values(), *cases.NATIVE[lane].values()]:
        target, _, name = selector.partition("::")
        require(target in TARGETS and re.fullmatch(r"\w+(?:::\w+)+", name),
                f"Invalid test selector {selector}")
        require(name not in tests[target], f"Duplicate selector {selector}")
        tests[target].append(name)
    return dict(tests)


def audit():
    for name, (path, groups) in ENUMS.items():
        coverage(name, variants((ROOT / path).read_text("utf-8"), name), groups)
    manager = (ROOT / "protocol/src/manager.rs").read_text("utf-8")
    coverage("Manager", manager_operations(manager), cases.MANAGER)
    keyboard = (ROOT / "protocol/src/keyboard.rs").read_text("utf-8")
    coverage("Keyboard", keyboard_commands(keyboard), cases.KEYBOARD)
    for lane in HOSTS:
        plan(lane)
    english, chinese = [inventory((ROOT / "docs" / f"platform-parity{suffix}.md").read_text("utf-8"))
                        for suffix in ("", ".zh")]
    require(english == chinese, "Workflow IDs, tasks or states differ between editions")
    return english


def command(*args, env=None):
    result = subprocess.run(args, cwd=ROOT, env=env, stdout=subprocess.PIPE, encoding="utf-8")
    if result.returncode:
        print(result.stdout, file=sys.stderr)
        result.check_returncode()
    return result.stdout


def revision():
    require(not command("git", "status", "--porcelain", "--untracked-files=all"),
            "Use a clean checkout for native reports and comparison")
    ids = command("git", "rev-parse", "HEAD", "HEAD^{tree}").splitlines()
    require(len(ids) == 2 and all(re.fullmatch("[0-9a-f]{40}", oid) for oid in ids),
            "Expected full commit and tree IDs")
    return {"commit": ids[0], "tree": ids[1]}


def batch_id(value):
    require(isinstance(value, str) and re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._-]{0,127}", value),
            "Supply the same nonempty --batch from the coordinator for this comparison")
    return value


def check_host(lane, system, machine, rustc):
    os_name, arch, host = HOSTS[lane]
    require(system == os_name and machine.lower() == arch
            and re.findall("^host: (.+)$", rustc, re.M) == [host],
            f"{lane} requires a native {host} toolchain, got {system} {machine} and {rustc}")
    return host


def build(host, targets):
    flags = ("--locked", "--workspace", "--target", host)
    command("cargo", "build", *flags)
    messages = command("cargo", "test", *flags, "--no-run", "--message-format=json-render-diagnostics")
    # As in rust_coverage.py, only accept test executables from this Cargo invocation.
    sources = {(ROOT / TARGETS[key]).resolve(): key for key in targets}
    binaries = {}
    for line in messages.splitlines():
        item = json.loads(line)
        if item["reason"] != "compiler-artifact" or not item["profile"]["test"] or not item["executable"]:
            continue
        key = sources.get(Path(item["target"]["src_path"]).resolve())
        if key:
            require(key not in binaries, f"Multiple test binaries for {key}")
            binaries[key] = Path(item["executable"])
    check_set("Unit test binaries", targets.keys(), binaries.keys())
    return binaries


def check_output(target, names, output):
    require(isinstance(output, str), f"No test output for {target}")
    require(re.findall(r"^running (\d+) tests?$", output, re.M) == [str(len(names))],
            f"{target}: expected a single run of {len(names)} tests")
    results = re.findall(r"^test (\S+) \.\.\. (.*)$", output, re.M)
    check_set(target, names, [name for name, _ in results])
    for name, status in results:
        require(status == "ok", f"{target}::{name} was {status}")
    summaries = re.findall(r"^test result: .*$", output, re.M)
    require(len(summaries) == 1 and re.fullmatch(
        rf"test result: ok\. {len(names)} passed; 0 failed; 0 ignored; 0 measured; "
        r"\d+ filtered out;(?: finished in [\d.]+s)?", summaries[0]),
        f"{target}: incomplete test summary {summaries}")


def execute(binary, target, names):
    require(names, f"Refusing an empty selection for {target}")
    with tempfile.TemporaryDirectory(prefix="velto-parity-") as directory:
        directory = str(Path(directory).resolve())
        env = os.environ.copy()
        for key in ("HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "XDG_CONFIG_HOME",
                    "XDG_CACHE_HOME", "TMP", "TEMP", "TMPDIR"):
            env[key] = directory
        env.pop("VELTO_TEST_PORT", None)
        flags = ("--exact", "--color", "never", *names)
        listing = command(binary, "--list", *flags, env=env)
        check_set(f"{target} discovery", names, re.findall(r"^(\S+): test$", listing, re.M))
        output = command(binary, "--format", "pretty", "--test-threads=1", *flags, env=env)
        check_output(target, names, output)
        print(f"{target}: {len(names)} passed")
        return output


def scope(rows, lane):
    return {
        "native_only": cases.NATIVE[lane],
        "unverified_workflows": [f"{task} {key} {state}" for key, task, state in rows if state != "both"],
        "outside_suite": OUTSIDE_SUITE,
    }


def run(lane, baseline, rows, batch):
    batch_id(batch)
    output = ROOT / "target" / "platform-parity" / f"{lane}.json"
    output.unlink(missing_ok=True)
    host = check_host(lane, platform.system(), platform.machine(), command("rustc", "-vV"))
    tests = plan(lane)
    binaries = build(host, tests)
    results = {key: execute(binaries[key], key, names) for key, names in tests.items()}
    require(baseline == revision(), "Checkout changed during the run")
    report = {**baseline, "batch": batch, "lane": lane, "host": host, "build": "ok",
              "scope": scope(rows, lane), "results": results}
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(f"Wrote {output}")


def unique_object(pairs):
    fields = dict(pairs)
    require(len(fields) == len(pairs), "Duplicate report field")
    return fields


def compare(reports, baseline, rows, batch):
    batch_id(batch)
    seen = set()
    for report in reports:
        require(isinstance(report, dict), "Invalid platform report")
        lane = report.get("lane")
        require(isinstance(lane, str) and lane in HOSTS and lane not in seen,
                f"Unknown or repeated lane {lane}")
        seen.add(lane)
        for key, value in {**baseline, "batch": batch, "host": HOSTS[lane][2], "build": "ok"}.items():
            require(report.get(key) == value, f"{lane}: expected {key} {value}, got {report.get(key)}")
        require(report.get("scope") == scope(rows, lane), f"{lane}: missing or changed scope")
        results = report.get("results")
        require(isinstance(results, dict), f"{lane}: missing results")
        tests = plan(lane)
        check_set(f"{lane} targets", tests.keys(), results.keys())
        for target, names in tests.items():
            check_output(f"{lane}/{target}", names, results[target])
    check_set("Platforms", HOSTS.keys(), seen)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument("--run", choices=HOSTS, help="Build and run the native regression selection")
    modes.add_argument("--compare", nargs=2, type=Path, metavar=("WINDOWS", "MACOS"))
    parser.add_argument("--batch", help="Unique comparison ID shared by both hosts")
    args = parser.parse_args()
    if args.run or args.compare:
        batch_id(args.batch)
    rows = audit()
    for key, task, state in rows:
        label = "pending, related check only" if state == "pending" else state
        print(f"{task} {key} [{label}] {cases.COMMON[key]}")
    for lane, extra in cases.NATIVE.items():
        for key, selector in extra.items():
            print(f"{lane} only: {key} {selector}")
    print(f"Workflow evidence: {dict(Counter(state for _, _, state in rows))}")
    print(f"Outside this suite: {OUTSIDE_SUITE}.")
    if not (args.run or args.compare):
        print("Static inventory only. No native results.")
        return
    baseline = revision()
    print(f"Batch {args.batch} commit {baseline['commit']} tree {baseline['tree']}", flush=True)
    if args.run:
        run(args.run, baseline, rows, args.batch)
    else:
        reports = [json.loads(path.read_text("utf-8"), object_pairs_hook=unique_object)
                   for path in args.compare]
        compare(reports, baseline, rows, args.batch)
        print(f"Both builds and {len(cases.COMMON)} shared regressions matched, plus native checks.")


if __name__ == "__main__":
    try:
        main()
    except (ValueError, OSError, subprocess.CalledProcessError) as error:
        sys.exit(f"Platform parity: {error}")
