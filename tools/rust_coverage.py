"""Measure line coverage of the reviewed, non-audio Rust unit tests."""

import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile


ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "target" / "coverage"
SCOPE = json.loads(Path(__file__).with_name("coverage_scope.json").read_text(encoding="utf-8"))


def run(*args, env=None):
    result = subprocess.run(args, cwd=ROOT, env=env, stdout=subprocess.PIPE, encoding="utf-8")
    if result.returncode:
        print(result.stdout, file=sys.stderr)
        result.check_returncode()
    return result.stdout


def toolchain():
    version = run("rustc", "-vV")
    fields = dict(line.split(": ", 1) for line in version.splitlines() if ": " in line)
    tools = Path(run("rustc", "--print", "target-libdir").strip()).parent / "bin"
    suffix = ".exe" if os.name == "nt" else ""
    cov, profdata = (tools / (name + suffix) for name in ("llvm-cov", "llvm-profdata"))
    for tool in (cov, profdata):
        if not tool.is_file():
            raise RuntimeError(f"Missing {tool}. Run rustup component add llvm-tools-preview.")
        if f"LLVM version {fields['LLVM version']}" not in run(tool, "--version"):
            raise RuntimeError(f"{tool} does not match rustc's LLVM {fields['LLVM version']}")
    return fields, cov, profdata


def build(host, env):
    build_dir = OUT / "build"
    messages = run(
        "cargo", "test", "--no-run", "--workspace", "--lib", "--bins", "--locked",
        "--target", host, "--target-dir", build_dir, "--message-format=json-render-diagnostics",
        env=dict(env, CARGO_BUILD_BUILD_DIR=str(build_dir), CARGO_INCREMENTAL="0",
                 CARGO_ENCODED_RUSTFLAGS="-Cinstrument-coverage", CARGO_PROFILE_TEST_OPT_LEVEL="0"),
    )
    # Use only this invocation's test artifacts. Other hashes can remain in Cargo's cache.
    binaries = {}
    targets = {ROOT / package / spec["target"]: package for package, spec in SCOPE.items()}
    for line in messages.splitlines():
        item = json.loads(line)
        if (item["reason"] == "compiler-artifact" and item["profile"]["test"]
                and item["executable"]):
            target = Path(item["target"]["src_path"])
            if target in targets:
                binaries[targets[target]] = Path(item["executable"])
    if missing := SCOPE.keys() - binaries.keys():
        raise RuntimeError(f"Missing unit test binaries for {sorted(missing)}")
    return binaries


def select(package, listing):
    available = {line.removesuffix(": test") for line in listing.splitlines()
                 if line.endswith(": test")}
    tests = SCOPE[package]["tests"]
    for name in tests:
        if re.search(r"(^|::)(audio|transport|graph_tests|live_tests)::", name):
            raise RuntimeError(f"Excluded test module in {package}: {name}")
    if not tests or len(set(tests)) != len(tests) or not set(tests) <= available:
        raise RuntimeError(f"Empty, duplicate or stale test list for {package}. "
                           f"Missing tests: {sorted(set(tests) - available)}")
    return {"selected": tests, "skipped": sorted(available.difference(tests))}


def execute(binaries, plan, work, env):
    profiles = []
    for package, binary in binaries.items():
        names = plan[package]["selected"]
        profile = work / f"{package}-%p-%m.profraw"
        output = run(binary, "--exact", "--format", "pretty", "--test-threads=1", *names,
                     env=dict(env, LLVM_PROFILE_FILE=str(profile)))
        passed = re.findall(r"^test (\S+) \.\.\. ok$", output, re.MULTILINE)
        raw = list(work.glob(f"{package}-*.profraw"))
        if sorted(passed) != sorted(names) or not raw:
            raise RuntimeError(f"Unexpected test results or missing profile for {package}\n{output}")
        print(f"{package}: {len(passed)} passed, {len(plan[package]['skipped'])} skipped")
        profiles.extend(raw)
    return profiles


def test_lines(source):
    """Skip rustfmt-formatted inline test modules and cfg(test) methods."""
    excluded = set()
    lines = source.splitlines()
    for i, line in enumerate(lines):
        if line.strip() != "#[cfg(test)]":
            continue
        indent = line[:line.index("#")]
        start = i + 1
        while start < len(lines) and lines[start].lstrip().startswith("#["):
            start += 1
        if start < len(lines) and lines[start].endswith(";"):
            continue  # External test modules have their own source files.
        if start < len(lines) and re.fullmatch(
                r"(?:pub(?:\([^)]*\))? )?fn \w+\(", lines[start].strip()):
            # rustfmt puts the closing parenthesis back at the function's indentation.
            start += 1
            while start < len(lines) and lines[start].startswith(indent + "    "):
                start += 1
            if start >= len(lines) or not lines[start].startswith(indent + ")"):
                raise RuntimeError(f"Review cfg(test) signature at line {i + 1}")
        if start >= len(lines) or not lines[start].endswith("{"):
            raise RuntimeError(f"Review cfg(test) block at line {i + 1}")
        end = lines.index(indent + "}", start + 1)
        excluded.update(range(i + 1, end + 2))
    return excluded


def parse_lcov(output, paths):
    counts = {}
    path = None
    for line in output.splitlines():
        if line.startswith("SF:"):
            path = Path(line[3:])
            if path not in paths or path in counts:
                raise RuntimeError(f"Unexpected or duplicate LLVM source: {path}")
            counts[path] = {}
        elif line.startswith("DA:"):
            number, hits, *_ = line[3:].split(",")
            counts[path][int(number)] = int(hits)
    if missing := paths - counts.keys():
        raise RuntimeError(f"Missing LLVM source data for {sorted(missing)}")
    return counts


def check_audio(path, counts):
    # Parsing validates track references. Installing an edit checks loop bounds,
    # and the optional stream, even when there is no device.
    # Keep these exceptions narrow. A change here requires reviewing the test scope.
    allowed = {
        "audio.rs": ("pub fn validate_routing(", "project.routing().map(|_| ())"),
        "transport.rs": (
            "pub(super) fn clamp_region(", "let state = &mut self.state;",
            "if state.loop_start >= beats {", "if state.loop_end > beats {",
            "pub(super) fn update_audio(", "if let (Some(audio), Some(project)) =",
        ),
    }
    if path.parts[-3:] == ("audio", "live", "input.rs"):
        allowed["input.rs"] = (
            "pub(crate) fn reconcile(&mut self, project: &Project) {",
            "if !self.held.is_empty() {",
        )
    # Clip queries can visit an empty curve index. Project changes discard
    # previews and check the empty media pool, without loading any samples.
    media = path.parts[-2:] == ("audio", "media.rs")
    empty_pool = "if self.current.0.is_empty() {"
    metadata = {
        "pub(crate) fn new(p: &'a Project) -> Self {",
        "let mut pitch = HashMap::<_, Vec<_>>::new();",
        "for instance in &p.curves.instances {",
        "Self { pitch }",
        "pub(crate) fn clear(&mut self) {",
        "self.preview = None;",
        "self.current.0.clear();",
        "pub(crate) fn reconcile(&mut self, project: &Project) {",
        empty_pool,
    }
    source = path.read_text(encoding="utf-8").splitlines()
    for number, hits in counts.items():
        if not hits:
            continue
        line = source[number - 1].strip()
        if media and (line in metadata or (
            line == "return;" and number > 1 and source[number - 2].strip() == empty_pool
        )):
            continue
        if line != "}" and not line.startswith(allowed.get(path.name, ())):
            raise RuntimeError(f"Unexpected audio execution at {path}:{number}")


def measure(cov, profdata, binaries, profiles, work):
    merged = work / "tests.profdata"
    run(profdata, "merge", "-sparse", "-o", merged, *profiles)
    sources = {ROOT / package / "src" / name
               for package, spec in SCOPE.items() for name in spec["sources"]}
    engine = ROOT / "engine" / "src"
    audit = {engine / "audio.rs", *(engine / "audio").rglob("*.rs")}
    if sources & audit:
        raise RuntimeError("Audio sources cannot be included in the report")
    objects = [f"--object={binary}" for binary in binaries.values()]
    output = run(cov, "export", "--format=lcov", "--skip-functions", "--skip-branches",
                 f"--instr-profile={merged}", *objects, "--sources", *sorted(sources | audit))
    counts = parse_lcov(output, sources | audit)
    for path in audit:
        check_audio(path, counts[path])
    files = {}
    for path in sorted(sources):
        excluded = test_lines(path.read_text(encoding="utf-8"))
        lines = {n: hits for n, hits in counts[path].items() if n not in excluded}
        if not lines:
            raise RuntimeError(f"No instrumented production lines in {path}")
        files[path.relative_to(ROOT).as_posix()] = lines
    return files


def totals(files):
    lines = sum(len(lines) for lines in files)
    covered = sum(hits > 0 for lines in files for hits in lines.values())
    return {"covered": covered, "lines": lines, "percent": round(100 * covered / lines, 2)}


def report(files, plan, fields, path):
    packages = {package: totals([data for name, data in files.items() if name.startswith(package + "/")])
                for package in SCOPE}
    modules = {name: totals([data]) for name, data in files.items()}
    total = totals(files.values())
    summary = {"rustc": fields["release"], "llvm": fields["LLVM version"], "host": fields["host"],
               "total": total, "packages": packages, "files": modules, "tests": plan}
    rows = ["Non-audio Rust line coverage", "", f"{'Source':40} {'Hit':>6} {'Lines':>6} {'Rate':>8}"]
    for name, item in {**modules, **packages, "TOTAL": total}.items():
        rows.append(f"{name:40} {item['covered']:6} {item['lines']:6} {item['percent']:7.2f}%")
    text = "\n".join(rows) + "\n"
    (path / "report.txt").write_text(text, encoding="utf-8")
    (path / "report.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    with (path / "lcov.info").open("w", encoding="utf-8", newline="\n") as stream:
        for name, lines in files.items():
            print(f"SF:{name}", file=stream)
            for number, hits in sorted(lines.items()):
                print(f"DA:{number},{hits}", file=stream)
            print(f"LF:{len(lines)}\nLH:{modules[name]['covered']}\nend_of_record", file=stream)
    print(f"\n{text}\nReports: {path}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--list", action="store_true", help="Build and list tests without running them")
    args = parser.parse_args()
    fields, cov, profdata = toolchain()
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=OUT) as directory:
        work = Path(directory)
        env = dict(os.environ, LLVM_PROFILE_FILE=str(work / "discovery-%p-%m.profraw"))
        binaries = build(fields["host"], env)
        env.update(TMP=directory, TEMP=directory, TMPDIR=directory)
        plan = {package: select(package, run(binaries[package], "--list", "--format", "terse", env=env))
                for package in SCOPE}
        if args.list:
            print(json.dumps(plan, indent=2))
            return
        profiles = execute(binaries, plan, work, env)
        files = measure(cov, profdata, binaries, profiles, work)
        report(files, plan, fields, Path(tempfile.mkdtemp(prefix="run-", dir=OUT)))


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, RuntimeError, subprocess.CalledProcessError) as exc:
        sys.exit(f"Coverage failed: {exc}")
