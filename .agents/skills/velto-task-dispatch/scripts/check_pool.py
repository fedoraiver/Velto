"""Read a Velto task pool without changing it or contacting T3."""

import argparse
from collections import Counter
from graphlib import CycleError, TopologicalSorter
import json
from pathlib import Path
import subprocess
import sys


DEPENDENCIES = ("needs", "integrationNeeds", "dependencies", "depends_on")


def default_pool():
    common = subprocess.check_output(
        ["git", "rev-parse", "--path-format=absolute", "--git-common-dir"],
        cwd=Path(__file__).resolve().parents[4],
        text=True,
    )
    return Path(common.strip()) / "velto-task-pool.json"


def unique_keys(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError(f"Duplicate JSON key {key!r}")
        result[key] = value
    return result


def identifier(value):
    return isinstance(value, str) and bool(value) and value == value.strip()


def read_pool(path):
    pool = json.loads(path.read_bytes(), object_pairs_hook=unique_keys)
    if not isinstance(pool, dict) or not isinstance(pool.get("tasks"), list):
        raise ValueError("Expected a tasks array")
    tasks = {}
    for n, task in enumerate(pool["tasks"]):
        if not isinstance(task, dict) or not identifier(task.get("code")) or "tag" in task:
            raise ValueError(f"tasks[{n}] must use code as its only task ID")
        code = task["code"]
        if code in tasks:
            raise ValueError(f"Duplicate task code {code!r}")
        if not identifier(task.get("status")):
            raise ValueError(f"Missing status for {code}")
        for field in ("threadId", "runId"):
            if task.get(field) is not None and not identifier(task[field]):
                raise ValueError(f"Invalid {field} for {code}")
        for field in DEPENDENCIES:
            refs = task.get(field, [])
            if not isinstance(refs, list) or not all(map(identifier, refs)):
                raise ValueError(f"Invalid {field} for {code}")
        tasks[code] = task
    return tasks


def report(tasks, expect=None, batch=None):
    selected = [c for c, t in tasks.items() if batch is None or t.get("batch") == batch]
    if expect:
        selected = [c for c in dict.fromkeys(expect) if c in tasks]
    missing = [c for c in dict.fromkeys(expect or []) if c not in tasks]
    details, unresolved, graph = [], [], {}
    # Include prerequisites outside the filter, without counting them as assignments.
    pending = selected.copy()
    while pending:
        code = pending.pop()
        if code in graph:
            continue
        row = tasks[code]
        refs = dict.fromkeys(ref for field in DEPENDENCIES for ref in row.get(field, []))
        graph[code] = [ref for ref in refs if ref in tasks]
        pending.extend(graph[code])
        for ref in refs:
            if ref not in tasks:
                unresolved.append({"code": code, "reference": ref})
    cycle = []
    try:
        TopologicalSorter(graph).prepare()
    except CycleError as error:
        cycle = error.args[1]

    for code in selected:
        row = tasks[code]
        if not (batch or expect) and row["status"] in ("validated", "superseded"):
            continue
        fields = ("code", "feedbackNumber", "title", "status", "clientRequestId",
                  "threadId", "runId", "base", "workerCommits", "commit", "integrationCommit",
                  "validatedAtCommit", "pending")
        entry = {k: row[k] for k in fields if k in row}
        if graph[code]:
            entry["dependencyStatus"] = {ref: tasks[ref]["status"] for ref in graph[code]}
        details.append(entry)
    return {
        "tasks": len(selected),
        "distinctThreads": len({tasks[c]["threadId"] for c in selected if tasks[c].get("threadId")}),
        "byStatus": dict(Counter(tasks[c]["status"] for c in selected)),
        "missing": missing,
        "unresolved": unresolved,
        "cycle": cycle,
        "rows": details,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pool", type=Path, help="Read this file instead of the shared Git pool")
    selection = parser.add_mutually_exclusive_group()
    selection.add_argument("--expect", nargs="+", metavar="CODE", help="Check specific task IDs")
    selection.add_argument("--batch", help="Show all tasks in one batch")
    args = parser.parse_args()
    if args.batch is not None and not identifier(args.batch):
        parser.error("Expected a batch name")
    try:
        tasks = read_pool(args.pool or default_pool())
        result = report(tasks, args.expect, args.batch)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        parser.error(str(error))
    sys.stdout.reconfigure(encoding="utf-8")
    print(json.dumps(result, indent=2, ensure_ascii=False))
    return int(bool(result["missing"] or result["cycle"] or (args.batch and not result["tasks"])))


if __name__ == "__main__":
    sys.exit(main())
