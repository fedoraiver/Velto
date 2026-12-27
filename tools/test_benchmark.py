"""Exercise benchmark statistics and report compatibility without running Cargo."""

import unittest

import benchmark


def report(factor=1):
    row = {"scale": {"notes": 64}, "batch": 2,
           "batch_ns": [factor * n for n in range(40, 0, -1)]}
    row.update(benchmark.summarize(row, 40))
    return {"method": {"samples": 40}, "environment": {}, "run": {}, "cases": {"parse": row}}


class BenchmarkTests(unittest.TestCase):
    def test_even_median_and_nearest_rank_p95_per_operation(self):
        row = report()["cases"]["parse"]
        self.assertEqual(row["median_ns"], 10.25)
        self.assertEqual(row["p95_ns"], 19)

    def test_comparison_uses_raw_batches_and_signed_percent_changes(self):
        base = report(2)
        base["cases"]["parse"]["median_ns"] = 0
        delta = benchmark.compare(report(), base)["cases"]["parse"]
        self.assertEqual(delta["median_pct"], -50)
        self.assertEqual(delta["p95_pct"], -50)
        self.assertEqual(benchmark.compare(report(3), base)["cases"]["parse"]["median_pct"], 50)

    def test_incompatible_baselines_are_rejected(self):
        for key, value in [("method", {"samples": 20}), ("cases", {})]:
            with self.subTest(key=key), self.assertRaises(ValueError):
                benchmark.compare(report(), {**report(), key: value})
        for key, value in [("scale", {"notes": 32}), ("batch", 5),
                           ("batch_ns", [0] * 40), ("batch_ns", [1] * 39)]:
            base = report()
            base["cases"]["parse"][key] = value
            with self.subTest(key=key), self.assertRaises(ValueError):
                benchmark.compare(report(), base)


if __name__ == "__main__":
    unittest.main()
