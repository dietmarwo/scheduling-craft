import sys
import unittest
from unittest.mock import patch

from scheduling_craft import shuttle, shuttle_hybrid


class ShuttleHybridTest(unittest.TestCase):
    def test_zero_budget_validates_and_copies_the_start(self):
        instance = dict(
            fleet_size=1, capacity=2, last_departure=1, wait_weight=1, ride_weight=1,
            arrivals=[dict(time=0, counts=[2])],
            routes=[dict(stops=[0], ride_times=[1], duration=1)],
        )
        initial = dict(objective_value=4, trips=[
            dict(vehicle=0, departure=1, route=0, board=[2]),
        ])
        published = []

        def observe(plan):
            published.append(shuttle.evaluate(instance, plan))
            plan["trips"].clear()

        result = shuttle_hybrid.solve(instance, time_limit=0, initial=initial,
                                      on_improvement=observe)
        self.assertEqual(published, [4])
        self.assertEqual(result.solution, initial)
        self.assertIsNot(result.solution, initial)
        self.assertLessEqual(result.first_feasible, result.elapsed)
        self.assertEqual(result.first_feasible, result.last_improvement)
        with self.assertRaisesRegex(ValueError, "objective_value"):
            shuttle_hybrid.solve(instance, initial=dict(initial, objective_value=0))

    def test_independent_flow_waves_allow_repeated_routes_and_unused_seats(self):
        try:
            import highspy  # noqa: F401
        except ImportError:
            self.skipTest("requires HiGHS")
        instance = dict(
            fleet_size=2, capacity=4, last_departure=13, wait_weight=1, ride_weight=1,
            arrivals=[dict(time=t, counts=n) for t, n in (
                (1, [2, 2, 1]), (1, [0, 1, 1]), (5, [2, 3, 3]),
                (9, [2, 3, 2]), (13, [1, 2, 1]),
            )],
            routes=[dict(stops=[0, 1, 2], ride_times=[1, 2, 3], duration=4),
                    dict(stops=[1, 2], ride_times=[1, 1], duration=5)],
        )
        result = shuttle_hybrid.solve(instance, time_limit=2, construction_only=True)
        self.assertIsNotNone(result.solution)
        self.assertEqual(shuttle.evaluate(instance, result.solution), result.solution["objective_value"])
        departures = sorted(trip["departure"] for trip in result.solution["trips"])
        self.assertEqual(departures[:7], [1, 1, 5, 5, 9, 9, 13])
        self.assertTrue(all(time == 13 for time in departures[7:]))
        runs = [stage for stage in result.stages if stage.stage == "wave"]
        self.assertEqual(len(runs), 4)
        self.assertTrue(all(stage.solver_limit > 0 for stage in runs))
        self.assertTrue(all(stage.solver_elapsed >= 0 for stage in runs))

    def test_lp_and_mip_stages_keep_the_best_checked_answer(self):
        try:
            import highspy  # noqa: F401
            import scipy  # noqa: F401
        except ImportError:
            self.skipTest("requires HiGHS and SciPy")
        instance = dict(
            fleet_size=1, capacity=2, last_departure=4, wait_weight=1, ride_weight=1,
            arrivals=[dict(time=0, counts=[2]), dict(time=1, counts=[2])],
            routes=[dict(stops=[0], ride_times=[2], duration=2)],
        )
        initial = dict(objective_value=14, trips=[dict(vehicle=0, departure=t, route=0, board=[2])
                                                  for t in (1, 3)])
        published = []
        result = shuttle_hybrid.solve(instance, time_limit=2, initial=initial,
                                      on_improvement=lambda plan: published.append(shuttle.evaluate(instance, plan)))
        self.assertEqual(shuttle.evaluate(instance, result.solution), 10)
        self.assertLessEqual(result.lower_bound, 10)
        self.assertEqual(published, [14, 10])
        self.assertIn("flow LP", [stage.stage for stage in result.stages])

    def test_missing_highs_keeps_the_baseline_available(self):
        instance = dict(
            fleet_size=1, capacity=2, last_departure=1, wait_weight=1, ride_weight=1,
            arrivals=[dict(time=0, counts=[2])],
            routes=[dict(stops=[0], ride_times=[1], duration=1)],
        )
        with patch.dict(sys.modules, {"highspy": None}):
            result = shuttle_hybrid.solve(instance, time_limit=1)
        self.assertEqual(shuttle.evaluate(instance, result.solution), 2)
        self.assertEqual(result.lower_bound, 0)
        self.assertEqual([stage.stage for stage in result.stages], ["backend import", "fallback"])
