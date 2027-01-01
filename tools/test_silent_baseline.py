"""Offline regressions with generated text and temporary JSON reports only."""

from contextlib import redirect_stderr, redirect_stdout
from copy import deepcopy
from io import StringIO
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import silent_baseline as baseline
from silent_measurements import TESTS, duration_ns, read_log


CONTEXT = {
    "run": {"commit": "1234567", "dirty": False, "conditions": "lab1 idle"},
    "environment": {"os": "Windows", "cpu": "test CPU", "arch": "AMD64",
                    "logical_cpus": 8, "rustc": "rustc 1.100.1", "profile": "test"},
    "fixture": "default features, fixtures v1",
}
LAYOUTS = ["five-direct tracks=5 sends=0", "dozens tracks=36 sends=0",
           "hundreds tracks=128 sends=0", "nested-buses tracks=78 sends=0",
           "dense-sends-and-keys tracks=56 sends=336", "mixed-folds tracks=102 sends=0"]


def log(source, lines):
    name, = [name for name, (key, _, _) in TESTS.items() if key == source]
    return "\n".join([
        "running 1 test", f"test {name} ... ok", "", "successes:", "",
        f"---- {name} stdout ----", *lines, "", "successes:", f"    {name}", "",
        "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 25 filtered out; finished in 0.1s",
    ])


def mixer(click="1.125"):
    return log("mixer", [
        f"{item} click_to_first_layout_ms={click} press_to_frame_ms=8.375 next_frame_ms=0.333"
        for item in LAYOUTS
    ])


def clock():
    def times(start, opened, measured, probes):
        return (f"Times {{ start: {start}, open: Some({opened}ms), measured: {measured}ms, "
                f"full_host_reads: {1 if start == 'None' else 2}, probes: {probes} }}")

    return log("editor_launch/virtual_clock", [
        f"simulated {path} queue to measured view fixed={fixed} adaptive={adaptive}"
        for path, fixed, adaptive in [
            ("Reopen", times("None", 8, 224, 1), times("None", 8, 64, 2)),
            ("Add", times("Some(8ms)", 224, 440, 1), times("Some(8ms)", 88, 144, 4)),
            ("Cold", times("Some(232ms)", 448, 664, 1), times("Some(96ms)", 176, 232, 4)),
        ]
    ])


def legacy(capture, gui=False):
    data = deepcopy(CONTEXT)
    data["run"]["utc"] = f"2026-01-01T00:00:{capture:02d}+00:00"
    del data["fixture"]
    method = {"version": 1, "driver_sha256": "a" * 64, "samples": 20, "warmups": 1,
              "unit": "ns/op"}
    if gui:
        method.update(unit="ns/frame", driver_sha256=["a" * 64, "b" * 64], gpu_measured=False,
                      input_hz=60, profile={"test": True})
    else:
        data["environment"]["profile"] = "release"
        del data["run"]["conditions"]
    data["method"] = method
    data["cases"] = {"case": {"batch": 1 if gui else 2, "batch_ns": list(range(1, 21)),
                              "scale": {"notes": 5}, "median_ns": 900, "p95_ns": 999}}
    return data


class SilentMeasurementTests(unittest.TestCase):
    def test_duration_units_preserve_nanoseconds(self):
        for text, ns in [("11ns", 11), ("2.009µs", 2009), ("4us", 4000),
                         ("2.000031ms", 2000031), ("1.000000009s", 1000000009)]:
            self.assertEqual(duration_ns(text), ns)
        for bad in ("-1ns", "NaN", "1.1ns", "1.1111µs", "1ms/op", "1", "2min"):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                duration_ns(bad)

    def test_capture_requires_a_complete_passing_exact_workload(self):
        good = mixer()
        cases = read_log(good)[1]
        self.assertEqual(len(cases), 18)
        self.assertEqual(cases["five-direct/next_frame"]["batch_ns"], [333000])
        for bad in (good.replace("... ok", "... ignored"), good.replace("result: ok", "result: FAILED"),
                    good.replace(" next_frame_ms=0.333", "", 1), good.split("25 filtered")[0],
                    good.replace("    panels::", "    wrong::"), good.replace("running 1", "running 2"),
                    good.replace("1 passed", "0 passed"), good.replace("layout_ms", "layout_us"),
                    good.replace("tracks=5 ", "tracks=7 "), good.replace("1.125", "9.000"),
                    good.replace("panels::", "unrelated::"), good + "\n" + good,
                    good.replace(LAYOUTS[0], LAYOUTS[1]), good.split("mixed-folds")[0],
                    "\n".join(line for line in good.splitlines() if "mixed-folds" not in line)):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                read_log(bad)

    def test_virtual_clock_rejects_inconsistent_stages_and_counters(self):
        good = clock()
        for old, bad in [("Some(176ms)", "Some(oops)"), ("Some(96ms)", "None"),
                         ("232ms", "200ms"), ("232ms", "665ms"),
                         ("full_host_reads: 2", "full_host_reads: 1")]:
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                read_log(good.replace(old, bad))

    def test_editor_stages_remain_separate_from_virtual_and_preaggregated_values(self):
        headless = log("editor_launch/headless", [
            "headless layout+mailbox=1.1ms synthetic publish=1µs upload=1ms "
            "release+accepted press=1.3ms response=400ns"])
        self.assertEqual(read_log(headless)[1]["release_press"]["batch_ns"], [1300000])
        startup = log("editor_launch/synthetic_1MiB", [
            f"synthetic 1 MiB {mode} {stage} median=1.33ms" for mode in ("serial", "overlap")
            for stage in ("two checks", "fixture init", "state readback", "total")])
        self.assertIn("overlap/total/median_of_11", read_log(startup)[1])
        status = log("editor_launch/status", [
            f"silent status build + JSON {name} bytes=200 median=1.25µs p95=3µs"
            for name in ("list_plugin_devices", "list_plugin_editors")])
        self.assertEqual(read_log(status)[1]["list_plugin_editors/p95_of_101"]["batch_ns"], [3000])
        with self.assertRaises(ValueError):
            read_log(status.replace("list_plugin_editors bytes=200", "list_plugin_devices bytes=199"))
        lines = []
        for restore in ("true", "false"):
            lines.append(f"silent restore={restore} spawn+dispatch=41µs init+IPC=600µs")
            for reopen in ("false", "true"):
                lines.append(f"silent restore={restore} reopen={reopen} view+metrics=2µs "
                             "placement=52µs focus=1300ns")
        worker = read_log(log("editor_launch/fixture_worker", lines))[1]
        self.assertEqual(worker["restore/reopen/focus"]["batch_ns"], [1300])
        self.assertEqual(worker["empty/init_ipc"]["batch_ns"], [600000])


class SilentBaselineTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.context = self.save("context.json", CONTEXT)

    def save(self, name, data):
        path = self.root / name
        text = data if isinstance(data, str) else json.dumps(data)
        path.write_text(text, encoding="utf-8")
        return path

    def rounds(self):
        return [[self.context, self.save(f"clock{i}.log", clock()),
                 self.save(f"mixer{i}.log", mixer(click))]
                for i, click in enumerate(("1.125", "2.125"))]

    def test_explicit_rounds_distinguish_measured_proxy_and_missing(self):
        report = baseline.collect(self.rounds())
        row = report["cases"]["mixer/dense-sends-and-keys/click_to_first_layout"]
        self.assertEqual(row["kind"], "measured")
        self.assertEqual(row["scale"], {"tracks": 56, "sends": 336})
        self.assertEqual((row["median_ns"], row["p95_ns"]), (1625000, 2125000))
        self.assertTrue(row["p95_is_max_rank"])
        virtual = report["cases"]["editor_launch/virtual_clock/Cold/adaptive"]
        self.assertEqual((virtual["kind"], virtual["median_ns"]), ("proxy", 232000000))
        self.assertIn("editor_launch/native_click_to_interactive", report["missing"])
        self.assertIn("editor_launch/fixture_worker", report["missing"])

    def test_existing_runners_share_the_machine_but_keep_their_units_and_raw_batches(self):
        rounds = [[self.save(f"engine{i}.json", legacy(i)), self.save(f"gui{i}.json", legacy(i, True))]
                  for i in range(2)]
        report = baseline.collect(rounds)
        engine, gui = report["cases"]["engine/case"], report["cases"]["gui/case"]
        self.assertEqual((engine["unit"], engine["median_ns"], engine["p95_ns"]), ("ns/op", 5.25, 9.5))
        self.assertEqual((gui["unit"], gui["median_ns"], gui["p95_ns"]), ("ns/frame", 10.5, 19))
        self.assertFalse(gui["p95_is_max_rank"])
        with self.assertRaises(ValueError):
            baseline.collect([[paths[0]] for paths in rounds])
        for section, key, value in [("method", "unit", "ms/op"), ("method", "warmups", 7),
                                    ("method", "driver_sha256", "b" * 64), ("run", "commit", "abcdef0"),
                                    ("environment", "cpu", "other CPU")]:
            bad = legacy(1)
            bad[section][key] = value
            self.save("engine1.json", bad)
            with self.subTest(key=key), self.assertRaises(ValueError):
                baseline.collect(rounds)

    def test_copied_json_is_not_an_independent_capture(self):
        for gui in (False, True):
            original = legacy(0, gui)
            a = self.save("original.json", original)
            original["cases"]["case"]["median_ns"] = 123
            b = self.save("copy.json", json.dumps(original, indent=2, sort_keys=True))
            with self.subTest(gui=gui), self.assertRaisesRegex(ValueError, "Reused benchmark"):
                baseline.collect([[a], [b]], "lab1 idle")

    def test_missing_reused_and_mismatched_inputs_cannot_be_pooled(self):
        a, b = self.rounds()
        changed = deepcopy(CONTEXT)
        changed["run"]["conditions"] = "busy"
        other = self.save("busy.json", changed)
        for bad in ([a], [a, a], [a, b[:-1]], [a, b[1:]], [a, b + [b[1]]], [a, [other, *b[1:]]]):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                baseline.collect(bad)

    def test_compare_recomputes_stats_and_flags_tail_only_regression(self):
        old = baseline.collect([[self.save(f"{i}.json", legacy(i))] for i in range(2)], "quiet")
        new = deepcopy(old)
        key = "engine/case"
        old["cases"][key]["p95_ns"] = 0
        new["run"]["commit"] = "abcdef0"
        new["cases"][key]["batch_ns"][-2:] = [38, 40]
        new["cases"][key]["batch_ns"][19] = 40
        delta = baseline.compare(new, old, 10)
        self.assertEqual(delta["regressions"], [key])
        self.assertEqual(delta["cases"][key]["regressed"], ["p95_pct"])
        self.assertEqual(delta["cases"][key]["p95_pct"], 100)
        self.assertFalse(baseline.compare(new, old, 100)["regressions"])
        for section, field, value in [("environment", "conditions", "busy"), ("environment", "arch", "arm"),
                                      ("methods", "engine", {}), ("cases", key, dict(old["cases"][key], unit="ms")),
                                      ("cases", key, dict(old["cases"][key], batch=8)),
                                      ("cases", key, dict(old["cases"][key], batch_ns=[1])),
                                      ("cases", key, dict(old["cases"][key], scale={}))]:
            bad = deepcopy(old)
            bad[section][field] = value
            with self.subTest(field=field), self.assertRaises(ValueError):
                baseline.compare(new, bad, 10)
        for bad in (-1, float("nan"), float("inf")):
            with self.assertRaises(ValueError):
                baseline.compare(new, old, bad)

    @patch("subprocess.Popen", side_effect=AssertionError("Must stay offline"))
    def test_cli_requires_inputs_and_never_overwrites_or_runs_programs(self, popen):
        a, b = self.rounds()
        previous = self.root / "base.json"
        output = self.root / "current.json"
        args = ["--round", *map(str, a), "--round", *map(str, b)]
        with redirect_stdout(StringIO()), redirect_stderr(StringIO()):
            with self.assertRaises(SystemExit):
                baseline.main([])
            self.assertEqual(baseline.main([*args, "--output", str(previous)]), 0)
            saved = previous.read_bytes()
            with self.assertRaises(SystemExit):
                baseline.main([*args, "--output", str(previous), "--baseline", str(previous)])
            self.assertEqual(previous.read_bytes(), saved)
            self.assertEqual(baseline.main([
                "--round", *map(str, a[:-1]), "--round", *map(str, b[:-1]),
                "--baseline", str(previous), "--output", str(output)]), 1)
        self.assertEqual(len(baseline.load(output)["comparison"]["missing"]), 18)
        popen.assert_not_called()


if __name__ == "__main__":
    unittest.main()
