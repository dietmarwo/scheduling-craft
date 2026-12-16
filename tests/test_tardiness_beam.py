import random
import unittest

import scheduling_craft as sc
from scheduling_craft import tardiness_beam


class TardinessBeamTests(unittest.TestCase):
    def test_matches_and_improves_existing_entry_point(self):
        rng = random.Random(731381)
        times = [rng.randint(1, 30) for _ in range(24)]
        total = sum(times)
        weights = [rng.randint(1, 10) for _ in times]
        dues = [rng.randint(total // 5, 4 * total // 5) for _ in times]
        problem = sc.parallel.CompactTardiness(
            [dict(processing_time=t, weight=w, due_date=d)
             for t, w, d in zip(times, weights, dues)],
            machines=1, horizon=total,
        )
        legacy = sc.solve(problem)
        outcome = tardiness_beam.solve(problem, initial=legacy.solution)
        assert outcome.solution is not None
        self.assertEqual(outcome.status, "feasible")
        self.assertGreater(outcome.beam.expanded, 0)
        self.assertLessEqual(outcome.objective, legacy.objective)
        self.assertEqual(sc.check(problem, outcome.solution).objective, outcome.objective)

    def test_exact_integers_and_cancelled_warm_start(self):
        weight = 2**64 - 1
        n = 19
        jobs = [dict(processing_time=1, weight=weight, due_date=0) for _ in range(n)]
        problem = sc.parallel.CompactTardiness(jobs, machines=1, horizon=n)
        result = tardiness_beam.solve(problem, bound="zero")
        self.assertTrue(result.beam.optimal)
        self.assertEqual(result.objective, weight * n * (n + 1) // 2)
        self.assertIsInstance(result.objective, int)
        cancel = sc.Cancellation()
        cancel.cancel()
        stopped = tardiness_beam.solve(
            problem, initial=result.solution, cancel=cancel, limits=sc.Limits(max_moves=None)
        )
        self.assertEqual(stopped.stop_reason, "cancelled")
        self.assertEqual(stopped.objective, result.objective)
        self.assertEqual(stopped.solution, result.solution)
        self.assertFalse(stopped.beam.optimal)
        self.assertEqual(stopped.beam.expanded, 0)

    def test_contract(self):
        jobs = [dict(processing_time=2, weight=3, due_date=1)]
        with self.assertRaises(ValueError):
            tardiness_beam.solve(sc.parallel.CompactTardiness(jobs, machines=2, horizon=2))
        with self.assertRaises(ValueError):
            tardiness_beam.solve(sc.parallel.CompactTardiness(jobs, machines=1, horizon=3))
        with self.assertRaises(ValueError):
            tardiness_beam.solve(sc.parallel.CompactTardiness(jobs, machines=1, horizon=2),
                                 limits=sc.Limits(workers=2))
        with self.assertRaises(TypeError):
            tardiness_beam.solve(sc.parallel.WeightedTardiness(jobs, machines=1, horizon=2))
        infeasible = tardiness_beam.solve(sc.parallel.CompactTardiness(jobs, machines=1, horizon=1))
        self.assertEqual(infeasible.status, "no_incumbent")
        self.assertIsNone(infeasible.objective)
