"""Small contract tests for the offline time and work sweep."""
import unittest

import scheduling_craft as sc
from benchmarks.release_sweep import digest, generated, sweep
from dataclasses import asdict


class ReleaseSweep(unittest.TestCase):
    def test_registry_and_instances(self):
        a, b = generated(121), generated(121)
        self.assertEqual(tuple(a), sc.capabilities())
        for key, problem in a.items():
            self.assertEqual(problem.model, key)
            self.assertEqual(digest(asdict(problem)), digest(asdict(b[key])))

    def test_cold_and_interrupted_warm(self):
        for key in ("tree_profit", "quay_calls"):
            problem = generated(121)[key]
            limits = sc.Limits(seconds=2, max_moves=10000)
            outcome = sweep(problem, limits, "cold", 121)
            self.assertIsNotNone(outcome["witness"])
            initial = sc.solve(problem, limits=limits).solution
            warm = sweep(problem, sc.Limits(seconds=1, max_moves=0), "warm", 121, initial)
            self.assertEqual(warm["start_value"], warm["objective"])


if __name__ == "__main__":
    unittest.main()
