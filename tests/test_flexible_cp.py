import importlib.util
import sys
import unittest

import scheduling_craft as sc
from scheduling_craft import flexible_cp


def operation(*choices):
    return {"alternatives": [{"machine": machine, "duration": duration}
                             for machine, duration in choices]}


def fixture(preemptive=False):
    return sc.shop.Flexible(
        2,
        [[operation((0, 2)), operation((1, 2)), operation((0, 2))],
         [operation((0, 2), (1, 2))]],
        preemption_allowed=preemptive,
    )


def placement(machine, start):
    return {"machine": machine, "fragments": [{"start": start, "end": start + 2}]}


class FlexibleCPTests(unittest.TestCase):
    def test_rejects_ineligible_models_and_invalid_limits(self):
        self.assertIsNone(flexible_cp.solve(fixture(), 0))
        with self.assertRaisesRegex(ValueError, "nonpreemptive"):
            flexible_cp.solve(fixture(preemptive=True), 0)
        for alternatives in (operation(), operation((2, 2)), operation((0, 2), (0, 3)),
                             operation((1, 0))):
            with self.subTest(alternatives=alternatives), self.assertRaises(ValueError):
                flexible_cp.solve(sc.shop.Flexible(2, [[alternatives]]), 0)
        for seconds in (-1, float("inf"), float("nan"), True):
            with self.subTest(seconds=seconds), self.assertRaisesRegex(ValueError, "seconds"):
                flexible_cp.solve(fixture(), seconds)
        with self.assertRaisesRegex(ValueError, "seed"):
            flexible_cp.solve(fixture(), 0, seed=-1)

    def test_rejects_corrupt_incumbent_and_region(self):
        problem = fixture()
        incumbent = {"jobs": [[placement(0, 0), placement(1, 2), placement(0, 4)],
                              [placement(0, 6)]]}
        invalid = {"jobs": [incumbent["jobs"][0], [placement(0, 1)]]}
        with self.assertRaisesRegex(ValueError, "invalid flexible incumbent"):
            flexible_cp.repair(problem, invalid, [], 0)
        with self.assertRaisesRegex(ValueError, "outside"):
            flexible_cp.repair(problem, incumbent, [(0, 3)], 0)
        self.assertEqual(flexible_cp.repair(problem, incumbent, [(1, 0)], 0), incumbent)

    @unittest.skipUnless(importlib.util.find_spec("ortools"), "requires optional OR-Tools")
    def test_checked_optimum_and_subprocess_boundary(self):
        problem = fixture()
        loaded = "ortools.sat.python.cp_model" in sys.modules
        result = flexible_cp.solve(problem, 8)
        self.assertIsNotNone(result)
        # The first job has three sequential operations of length two.
        self.assertEqual(sc.check(problem, result).objective, 6)
        self.assertEqual("ortools.sat.python.cp_model" in sys.modules, loaded)

    @unittest.skipUnless(importlib.util.find_spec("ortools"), "requires optional OR-Tools")
    def test_repair_releases_only_requested_choices(self):
        problem = fixture()
        incumbent = {"jobs": [[placement(0, 0), placement(1, 2), placement(0, 4)],
                              [placement(0, 6)]]}
        result = flexible_cp.repair(problem, incumbent, [(1, 0)], 8)
        self.assertEqual(sc.check(problem, result).objective, 6)
        self.assertEqual([p["machine"] for p in result["jobs"][0]], [0, 1, 0])


if __name__ == "__main__":
    unittest.main()
