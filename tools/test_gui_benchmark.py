"""Check GUI report contracts without running the desktop or Cargo."""

from copy import deepcopy
import json
from pathlib import Path
import subprocess
import unittest
from unittest.mock import patch

import gui_benchmark as gui


def fixture():
    frames = [
        dict.fromkeys(gui.COUNTERS, i) | {"ui_ns": 100 * i, "tessellation_ns": 200 * i}
        for i in range(20, 0, -1)
    ]
    return {"frames": {name: frames for name in gui.GESTURES}, "scale": {"tracks": 24}}


def report():
    cases, resources = gui.measurements(fixture(), 20)
    return {"cases": cases, "resources": resources, "method": {"samples": 20},
            "environment": {}, "run": {}, "snapshots": {"en": {"mesh_hash": "old"}}}


class GuiBenchmarkTests(unittest.TestCase):
    @patch("gui_benchmark.subprocess.run")
    def test_only_the_current_ui_artifact_is_used(self, run):
        artifact = {"reason": "compiler-artifact", "profile": {"test": True},
                    "target": {"name": "velto-gui", "src_path": str(gui.ROOT / "ui/src/main.rs")},
                    "executable": "current"}
        other = dict(artifact, target={"name": "velto-gui", "src_path": str(Path("other.rs"))})
        run.return_value.stdout = "\n".join(map(json.dumps, [other, artifact]))
        self.assertEqual(gui.build()[0], "current")
        args = run.call_args.args[0]
        self.assertEqual(args[args.index("-p") + 1], "velto-ui")
        self.assertEqual(args[args.index("--bin") + 1], "velto-gui")
        self.assertEqual(run.call_args.kwargs["env"]["CARGO_BUILD_BUILD_DIR"], str(gui.BUILD))
        run.return_value.stdout = json.dumps(other)
        with self.assertRaises(ValueError):
            gui.build()

    @patch("gui_benchmark.subprocess.run")
    def test_exact_name_and_one_result_are_required(self, run):
        passed = f"test {gui.ACCEPTANCE} ... ok\n"
        row = 'VELTO_GUI {"case":1}\n'
        run.return_value = subprocess.CompletedProcess([], 0, passed + row)
        self.assertEqual(gui.experiment("binary", gui.ACCEPTANCE), {"case": 1})
        for lines in (row, passed, passed + row * 2, passed.replace("ok", "ignored") + row,
                      passed.replace(gui.ACCEPTANCE, gui.TIMING) + row, passed * 2 + row):
            run.return_value.stdout = lines
            with self.assertRaises(ValueError):
                gui.experiment("binary", gui.ACCEPTANCE)

    def test_stages_use_independent_distributions_and_resource_ranges(self):
        data = report()
        self.assertEqual(data["cases"]["piano/zoom/ui"]["median_ns"], 1050)
        self.assertEqual(data["cases"]["piano/zoom/tessellation"]["p95_ns"], 3800)
        self.assertEqual(data["resources"]["arrangement/scroll"]["vertices"], {"min": 1, "max": 20})
        bad = fixture()
        bad["frames"]["piano/zoom"][0]["vertices"] = -1
        with self.assertRaises(ValueError):
            gui.measurements(bad, 20)
        with self.assertRaises(ValueError):
            gui.measurements(fixture(), 21)

    def test_comparison_reports_visual_and_resource_changes_separately(self):
        old = report()
        current = deepcopy(old)
        current["snapshots"]["en"]["mesh_hash"] = "new"
        current["resources"]["piano/zoom"]["primitives"]["max"] += 2
        delta = gui.compare(current, old)
        self.assertEqual(delta["changed_snapshots"], {"en": ["mesh_hash"]})
        self.assertEqual(delta["peak_delta"]["piano/zoom"]["primitives"], 2)
        self.assertEqual(delta["cases"]["arrangement/drag/ui"]["median_pct"], 0)
        for key, value in [("snapshots", {}), ("method", {"samples": 0}), ("cases", {})]:
            with self.assertRaises(ValueError):
                gui.compare(current, dict(old, **{key: value}))

    def test_pixel_checks_distinguish_elision_from_clipping_and_faint_text(self):
        probe = {"clipped": False, "elided": False, "ink_pixels": 58, "contrast_p95": 4.5}
        probes = {"Settings": probe, "Long title": dict(probe, elided=True)}
        frame = {"glyphs_available": True, "labels": dict.fromkeys(probes),
                 "expected_elisions": ["Long title"], "pixels": {"probes": probes}}
        self.assertEqual(gui.pixel_issues({"en": frame}), [])
        optional = frame | {"expected_elisions": [], "optional_elisions": list(probes)}
        self.assertEqual(gui.pixel_issues({"en": optional}), [])
        for field, value in [("clipped", True), ("elided", True), ("ink_pixels", 0),
                             ("contrast_p95", None), ("contrast_p95", 4.49)]:
            bad = deepcopy(frame)
            bad["pixels"]["probes"]["Settings"][field] = value
            self.assertIn("Settings", gui.pixel_issues({"en": bad})[0])
        for change in [{"expected_elisions": []}, {"glyphs_available": False},
                       {"pixels": {"probes": {}}}]:
            self.assertTrue(gui.pixel_issues({"en": frame | change}))


if __name__ == "__main__":
    unittest.main()
