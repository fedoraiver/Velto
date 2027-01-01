"""Generated timing records only. No subprocesses, native windows or plug-ins."""

from collections import Counter
from copy import deepcopy
import json
from pathlib import Path
import tempfile
import unittest

import editor_timeline as timeline


def row(role, stage, at, request=0, generation=7, slot=0, value=0, duration=None, ok=True):
    return {"role": role, "stage": stage, "at_ns": at, "request": request,
            "generation": 0 if role == "desktop" else generation, "slot": slot,
            "value": value, "duration_ns": duration, "ok": ok}


def desktop(path, attempt=1, ticket=23, generation=7):
    stages = [("add_intent" if path == "add" else "open_intent", 0)]
    if path == "add":
        stages.append(("placement_queued", 0))
    stages.extend([("job_queued", 0), ("inspect_queued", 0)])
    if path != "reopen":
        stages.extend([("start_queued", 0), ("start_accepted", 0)])
    ready = "saved_host_ready" if path == "saved_first_start" else "host_ready"
    stages.extend([(ready, generation), ("show_queued", ticket), ("editor_ready", 0),
                   ("handoff", 0), ("stream_bytes", 32), ("first_frame", 0),
                   ("upload_bytes", 32), ("input_queued", 0), ("later_frame", 0)])
    return [row("desktop", key, 10000 * attempt + i * 10, attempt, value=value)
            for i, (key, value) in enumerate(stages)]


def observations():
    # These clocks deliberately disagree. No ordering exists across files.
    ui = desktop("saved_first_start") + desktop("reopen", 2, 87)
    engine = [row("engine", "process_spawn", 13, duration=3),
              row("engine", "host_create", 19, duration=12),
              row("engine", "mapping_bytes", 23, value=256),
              row("engine", "state_load", 35, duration=9),
              row("engine", "state_bytes", 37, value=2048)]
    worker = [row("worker", "state_verify", 900000, duration=700),
              row("worker", "binary_verify", 900001, duration=550),
              row("worker", "create_with_state", 900500, duration=340)]
    for ticket, seq, offset in [(23, 8, 0), (87, 90, 200)]:
        engine += [row("engine", "open_grant", 40 + offset, ticket),
                   row("engine", "open_dispatch", 46 + offset, ticket, value=seq)]
        worker += [row("worker", "vendor_open", 901000 + offset, seq, duration=29 + offset),
                   row("worker", "mount", 901010 + offset, seq, duration=6)]
    return [ui, engine, worker]


class EditorTimelineTests(unittest.TestCase):
    def test_independent_clocks_saved_state_then_reopen(self):
        cold, warm = timeline.capture(observations(), Counter())
        self.assertEqual((cold["path"], warm["path"]), ("saved_first_start", "reopen"))
        self.assertEqual(cold["observed_ns"]["host_create"], 12)
        self.assertEqual(cold["observed_ns"]["state_verify"], 700)
        self.assertEqual(cold["observed_ns"]["binary_verify"], 550)
        self.assertEqual(cold["observed_ns"]["grant_to_dispatch"], 6)
        self.assertEqual(cold["observed_ns"]["vendor_open"], 29)
        self.assertEqual(warm["observed_ns"]["vendor_open"], 229)
        self.assertNotIn("host_create", warm["observed_ns"])
        self.assertNotIn("state_bytes", warm["resources"])
        self.assertEqual(cold["resources"]["state_bytes"], 2048)
        self.assertEqual(warm["resources"]["streams"], 1)
        self.assertEqual(warm["proxy_ns"]["input_to_changed_frame"], 10)
        self.assertNotIn("input_to_changed_frame", warm["observed_ns"])
        report = timeline.summarize("saved_first_start", [cold])
        self.assertEqual(report["missing_count"]["preset_restore"], 1)

    def test_gpu_sample_and_two_process_creations_are_counted_separately(self):
        files = observations()
        upload = next(e for e in files[0] if e["stage"] == "upload_bytes")
        upload["value"] = 0
        files[0].insert(files[0].index(upload), dict(upload, stage="sample_readback_bytes", value=4))
        files[1].insert(1, row("engine", "process_spawn", 15, duration=2))
        cold, _ = timeline.capture(files, Counter())
        self.assertEqual(cold["resources"]["upload_bytes"], 0)
        self.assertEqual(cold["resources"]["sample_readback_bytes"], 4)
        self.assertEqual(cold["resources"]["processes_spawned"], 2)
        self.assertEqual(cold["observed_ns"]["process_spawn"], 5)
        files[1].insert(2, row("engine", "process_spawn", 16, duration=1))
        with self.assertRaises(ValueError):
            timeline.capture(files, Counter())

    def test_reopen_needs_same_slot_generation_and_a_previous_handoff(self):
        for change in ("slot", "generation", "no_handoff"):
            first = desktop("add")
            second = desktop("reopen", 2, 87)
            marker = next(e for e in second if e["stage"] == "host_ready")
            if change == "no_handoff":
                first = first[:6]
            else:
                marker["slot" if change == "slot" else "value"] += 1
            add, unknown = timeline.capture([first + second], Counter())
            self.assertEqual(add["path"], "add")
            self.assertEqual(unknown["path"], "unclassified")

    def test_absent_dispatch_never_guesses_worker_from_the_ticket_or_order(self):
        files = observations()
        files[1] = [r for r in files[1] if r["stage"] != "open_dispatch"]
        for attempt in timeline.capture(files, Counter()):
            self.assertNotIn("vendor_open", attempt["observed_ns"])
            self.assertIn("grant_to_dispatch",
                          timeline.summarize(attempt["path"], [attempt])["missing_count"])

    def test_retries_cancelled_and_failed_spans_do_not_become_successes(self):
        failed = [row("desktop", "add_intent", 0, 1), row("desktop", "failed", 10, 1)]
        retry = [row("desktop", "add_intent", 20, 2), row("desktop", "retry", 21, 2),
                 row("desktop", "cancelled", 50, 2)]
        failures = Counter()
        attempts = timeline.capture([failed + retry, [
            row("engine", "host_create", 400, duration=100, ok=False)]], failures)
        summary = timeline.summarize("add", attempts)
        self.assertEqual((summary["failed"], summary["retries"], summary["cancelled"]), (1, 1, 1))
        self.assertEqual(summary["missing_count"]["handoff_to_frame"], 2)
        self.assertEqual(failures, {"host_create": 1})
        self.assertNotIn("host_create", summary["observed_ns"])

    def test_invalid_timing_or_ambiguous_scope_is_rejected(self):
        for change in ({"duration_ns": 14}, {"at_ns": True}, {"input": "not permitted"},
                       {"stage": "truncated"}, {"role": "desktop"}, {"request": 2}):
            files = observations()
            files[1][0].update(change)
            with self.subTest(change=change), self.assertRaises(ValueError):
                timeline.capture(files, Counter())
        with self.assertRaises(ValueError):
            timeline.capture(observations() + [desktop("add")], Counter())
        with self.assertRaises(ValueError):
            timeline.interval({}, "invalid", row("engine", "open_grant", 1),
                              row("worker", "mount", 2))

    def test_quantiles_coverage_and_baseline_provenance(self):
        stats = timeline.distribution(range(1, 21))
        self.assertEqual(stats, {"n": 20, "median": 10.5, "p95": 19, "p95_is_max_rank": False})
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            for pid, rows in enumerate(observations()):
                (root / f"editor-timeline-{pid}.jsonl").write_text(
                    "".join(json.dumps(r) + "\n" for r in rows), encoding="utf-8")
            baseline = timeline.collect([root], [], "before", "lab")
            self.assertEqual(baseline["missing_paths"], ["add"])
            with self.assertRaises(ValueError):
                timeline.collect([root, root], [], "before", "lab")
            current = deepcopy(baseline)
            del current["paths"]["reopen"]["observed_ns"]["mount"]
            self.assertIn("reopen/observed_ns/mount", timeline.compare(current, baseline)["lost"])
            current["conditions"] = "other lab"
            with self.assertRaises(ValueError):
                timeline.compare(current, baseline)

    def test_virtual_log_is_never_a_desktop_observation(self):
        name = "plugin_launch::tests::timing::editor_launch_virtual_clock_benchmark"
        times = "Times { start: None, open: Some(5ms), measured: 11ms, full_host_reads: 2, probes: 1 }"
        output = [f"simulated {p} queue to measured view fixed={times} adaptive={times}"
                  for p in ("Cold", "Add", "Reopen")]
        with tempfile.TemporaryDirectory() as folder:
            log = Path(folder) / "clock.log"
            log.write_text("\n".join([
                f"test {name} ... ok", f"---- {name} stdout ----", *output, "successes:",
                "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out",
            ]), encoding="utf-8")
            report = timeline.collect([], [log], "fixture", "synthetic")
            self.assertEqual(len(report["virtual_proxy_ns"]), 6)
            self.assertEqual(report["missing_paths"], ["add", "saved_first_start", "reopen"])
            self.assertEqual(report["paths"]["add"]["observed_ns"], {})
