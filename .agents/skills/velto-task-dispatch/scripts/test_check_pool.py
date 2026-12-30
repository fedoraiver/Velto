"""Exercise the read-only dispatcher check against isolated task pools."""

import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


class PoolTests(unittest.TestCase):
    def check(self, rows, *args, status=0):
        with tempfile.TemporaryDirectory() as directory:
            file = Path(directory) / "test pool.json"
            raw = rows if isinstance(rows, str) else json.dumps({"tasks": rows})
            file.write_bytes(raw.encode())
            script = Path(__file__).resolve().with_name("check_pool.py")
            result = subprocess.run(
                [sys.executable, "-B", str(script), "--pool", file.name, *args],
                cwd=directory, capture_output=True, encoding="utf-8",
            )
            self.assertEqual(result.returncode, status, result.stderr)
            self.assertEqual(file.read_bytes(), raw.encode())
            self.assertEqual(list(file.parent.iterdir()), [file])
            return json.loads(result.stdout) if status != 2 else result.stderr

    def test_grouped_feedback_counts_one_thread_and_preserves_both_results(self):
        rows = [
            dict(code="A1", status="validated", threadId="one", batch="ui", feedbackNumber=4),
            dict(code="A2", status="in_progress", threadId="one", batch="ui", feedbackNumber=5),
            dict(code="B", status="paused"),
        ]
        report = self.check(rows, "--batch", "ui")
        self.assertEqual((report["tasks"], report["distinctThreads"]), (2, 1))
        self.assertEqual([r["feedbackNumber"] for r in report["rows"]], [4, 5])
        self.assertEqual(report["byStatus"], {"validated": 1, "in_progress": 1})

    def test_expected_codes_reconcile_repeated_and_missing_reports(self):
        rows = [dict(code="086", status="validated", runId="later", workerCommits=["a", "b"])]
        report = self.check(rows, "--expect", "086", "086", "A", status=1)
        self.assertEqual(report["missing"], ["A"])
        self.assertEqual(report["rows"], rows)
        self.check(rows, "--batch", "unknown", status=1)

    def test_partial_check_follows_dependencies_outside_the_batch(self):
        rows = [
            dict(code="A", status="pending", batch="ui", integrationNeeds=["B"]),
            dict(code="B", status="paused", needs=["user"]),
            dict(code="C", status="pending", needs=["missing"]),
        ]
        report = self.check(rows, "--batch", "ui")
        self.assertEqual(report["rows"][0]["dependencyStatus"], {"B": "paused"})
        self.assertEqual(report["unresolved"], [{"code": "B", "reference": "user"}])
        self.assertEqual(report["tasks"], 1)

    def test_cycle_blocks_the_affected_chain_only(self):
        rows = [
            dict(code="A", status="pending", needs=["B"]),
            dict(code="B", status="pending", depends_on=["A"]),
            dict(code="C", status="pending", related=["A"]),
        ]
        self.assertEqual(set(self.check(rows, "--expect", "A", status=1)["cycle"]), {"A", "B"})
        self.assertFalse(self.check(rows, "--expect", "C")["cycle"])

    def test_summary_does_not_reopen_completed_or_superseded_tasks(self):
        rows = [
            dict(code="A", status="validated"),
            dict(code="B", status="superseded"),
            dict(code="C", status="deferred"),
        ]
        report = self.check(rows)
        self.assertEqual(report["tasks"], 3)
        self.assertEqual(report["rows"], rows[2:])

    def test_ambiguous_or_corrupt_records_fail_without_a_partial_result(self):
        row = dict(code="A", status="pending")
        for bad in (
            [row, row], [dict(row, tag="alias")], [dict(row, needs="B")],
            [dict(row, code=86)], '{"tasks":[],"tasks":[]}', '{"tasks":',
        ):
            with self.subTest(bad=bad):
                self.assertIn("error:", self.check(bad, status=2))


if __name__ == "__main__":
    unittest.main()
