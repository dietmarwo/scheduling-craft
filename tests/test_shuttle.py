import copy
from time import monotonic, sleep
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from scheduling_craft import shuttle


class ShuttleTest(unittest.TestCase):
    def test_waiting_for_a_shared_departure(self):
        # The vehicle cannot return before the cutoff, so one trip must wait
        # for the later passenger and serve both stops.
        instance = dict(
            fleet_size=1, capacity=3, wait_weight=1, ride_weight=2, last_departure=6,
            arrivals=[dict(time=3, counts=[0, 0, 1]), dict(time=1, counts=[2, 0, 0])],
            routes=[
                dict(stops=[0], ride_times=[2], duration=9),
                dict(stops=[2], ride_times=[3], duration=6),
                dict(stops=[0, 2], ride_times=[2, 5], duration=7),
            ],
        )
        result = shuttle.solve(instance)
        # Two passengers wait two units and ride two, one rides five: 4 + 8 + 10.
        self.assertEqual(shuttle.evaluate(instance, result), 22)
        self.assertEqual(result["trips"], [
            dict(vehicle=0, departure=3, route=2, board=[2, 1]),
        ])
        invalid = copy.deepcopy(result)
        invalid["trips"][0]["departure"] = 2
        with self.assertRaisesRegex(ValueError, "insufficient released"):
            shuttle.evaluate(instance, invalid)
        for change in (dict(departure=7), dict(vehicle=1)):
            invalid = copy.deepcopy(result)
            invalid["trips"][0].update(change)
            with self.assertRaises(ValueError):
                shuttle.evaluate(instance, invalid)
        with self.assertRaises(ValueError):
            shuttle.evaluate(instance, dict(trips=[], objective_value=0))

    def test_round_trip_returns_and_simultaneous_partial_loads(self):
        instance = dict(
            fleet_size=2, capacity=2, wait_weight=1, ride_weight=1, last_departure=3,
            arrivals=[dict(time=0, counts=[2]), dict(time=0, counts=[3])],
            routes=[dict(stops=[0], ride_times=[1], duration=3)],
        )
        result = shuttle.solve(instance)
        self.assertEqual(shuttle.evaluate(instance, result), 8)
        trips = result["trips"]
        self.assertEqual(sorted(trip["departure"] for trip in trips), [0, 0, 3])
        self.assertEqual(len({trip["vehicle"] for trip in trips if trip["departure"] == 0}), 2)
        invalid = copy.deepcopy(result)
        invalid["trips"][-1]["departure"] = 2
        with self.assertRaisesRegex(ValueError, "previous trip"):
            shuttle.evaluate(instance, invalid)
        invalid = copy.deepcopy(result)
        invalid["trips"][0]["board"][0] = 3
        with self.assertRaisesRegex(ValueError, "capacity"):
            shuttle.evaluate(instance, invalid)
        with self.assertRaisesRegex(ValueError, "objective_value"):
            shuttle.evaluate(instance, dict(result, objective_value=9))

    def test_infeasible_and_empty_instances(self):
        instance = dict(
            fleet_size=1, capacity=1, wait_weight=1, ride_weight=1, last_departure=1,
            arrivals=[dict(time=0, counts=[2])],
            routes=[dict(stops=[0], ride_times=[1], duration=2)],
        )
        self.assertIsNone(shuttle.solve(instance))
        self.assertIsNone(shuttle.solve(dict(instance, arrivals=[dict(time=2, counts=[1])])))
        self.assertIsNone(shuttle.solve(dict(instance, routes=[])))
        empty = dict(instance, fleet_size=0, arrivals=[dict(time=5, counts=[0])])
        self.assertEqual(shuttle.solve(empty, time_limit=0), dict(trips=[], objective_value=0))

    def test_optional_optimizer_handles_larger_releases(self):
        instance = dict(
            fleet_size=2, capacity=5, wait_weight=1, ride_weight=2, last_departure=12,
            arrivals=[dict(time=0, counts=[11]), dict(time=4, counts=[4])],
            routes=[dict(stops=[0], ride_times=[1], duration=4)],
        )
        self.assertEqual(shuttle.evaluate(instance, shuttle.solve(instance, time_limit=1)), 34)

    def test_retries_after_construction_portfolio_and_backend_failure(self):
        instance = dict(
            fleet_size=1, capacity=10, wait_weight=1, ride_weight=1, last_departure=5,
            arrivals=[dict(time=0, counts=[15])],
            routes=[dict(stops=[0], ride_times=[1], duration=4)],
        )
        plan = dict(objective_value=35, trips=[
            dict(vehicle=0, departure=0, route=0, board=[10]),
            dict(vehicle=0, departure=4, route=0, board=[5]),
        ])
        with (patch.object(shuttle, "_greedy", side_effect=[None] * 9 + [plan]) as greedy,
              patch.object(shuttle, "_reverse", return_value=None),
              patch.object(shuttle, "_wave_floor", side_effect=RuntimeError),
              patch.object(shuttle, "_cp_search", side_effect=RuntimeError)):
            result = shuttle.solve(instance)
        self.assertEqual(greedy.call_count, 10)
        self.assertEqual(shuttle.evaluate(instance, result), 35)

    def test_initial_dispatch_is_checked_and_retained(self):
        instance = dict(
            fleet_size=1, capacity=15, wait_weight=1, ride_weight=1, last_departure=5,
            arrivals=[dict(time=0, counts=[15])],
            routes=[dict(stops=[0], ride_times=[1], duration=4)],
        )
        initial = dict(objective_value=30, trips=[
            dict(vehicle=0, departure=1, route=0, board=[15]),
        ])
        self.assertEqual(shuttle.solve(instance, time_limit=0, initial=initial), initial)
        with self.assertRaisesRegex(ValueError, "objective_value"):
            shuttle.solve(instance, initial=dict(initial, objective_value=0))
        with (patch.object(shuttle, "_greedy", return_value=None),
              patch.object(shuttle, "_reverse", return_value=None),
              patch.object(shuttle, "_cp_search", side_effect=RuntimeError) as optimize):
            result = shuttle.solve(instance, initial=initial)
        optimize.assert_called_once()
        self.assertEqual(shuttle.evaluate(instance, result), 30)
        self.assertEqual(result, initial)
        self.assertIsNot(result, initial)
        self.assertIsNot(result["trips"], initial["trips"])

    def test_wave_floor_solves_shared_loads_with_final_departure_slack(self):
        try:
            from ortools.sat.python import cp_model
        except ImportError:
            self.skipTest("requires scheduling-craft[cp]")
        self.assertIsNotNone(cp_model)
        instance = dict(
            fleet_size=2, capacity=4, wait_weight=1, ride_weight=1, last_departure=11,
            arrivals=[dict(time=time, counts=[2, 2, 2, 2]) for time in (1, 5, 11)],
            routes=[dict(stops=[0, 1], ride_times=[1, 2], duration=4),
                    dict(stops=[0, 2], ride_times=[1, 2], duration=4),
                    dict(stops=[1, 3], ride_times=[1, 2], duration=4)],
        )
        with (patch.object(shuttle, "_greedy", return_value=None),
              patch.object(shuttle, "_reverse", return_value=None),
              patch.object(shuttle, "_cp_search", side_effect=RuntimeError)):
            result = shuttle.solve(instance, time_limit=2)
        self.assertEqual(shuttle.evaluate(instance, result), 36)
        self.assertEqual(sorted(row["departure"] for row in result["trips"]), [1, 1, 5, 5, 11, 11])

    def test_wave_floor_shifts_grid_to_fit_staggered_releases(self):
        try:
            from ortools.sat.python import cp_model
        except ImportError:
            self.skipTest("requires scheduling-craft[cp]")
        self.assertIsNotNone(cp_model)
        instance = dict(
            fleet_size=2, capacity=4, wait_weight=1, ride_weight=1, last_departure=11,
            arrivals=[dict(time=time, counts=[4]) for time in (1, 3, 5, 7, 9, 11)],
            routes=[dict(stops=[0], ride_times=[1], duration=4)],
        )
        case = shuttle._Case(instance)
        self.assertIsNone(shuttle._wave_floor(case, monotonic() + 2, seed=0))
        result = shuttle._shifted_wave_floor(case, monotonic() + 2, seed=0)
        self.assertEqual(shuttle.evaluate(instance, result), 48)
        self.assertEqual(sorted(row["departure"] for row in result["trips"]), [3, 3, 7, 7, 11, 11])

    def test_zero_and_interrupted_search_preserve_checked_small_incumbent(self):
        instance = dict(
            fleet_size=1, capacity=2, wait_weight=1, ride_weight=1, last_departure=5,
            arrivals=[dict(time=0, counts=[2])],
            routes=[dict(stops=[0], ride_times=[1], duration=4)],
        )
        initial = dict(objective_value=4, trips=[
            dict(vehicle=0, departure=1, route=0, board=[2]),
        ])
        with (patch.object(shuttle, "_greedy", return_value=None) as greedy,
              patch.object(shuttle, "_reverse", return_value=None) as reverse,
              patch.object(shuttle, "_small_search", side_effect=TimeoutError) as small,
              patch.object(shuttle, "_cp_search") as optimize):
            self.assertIsNone(shuttle.solve(instance, time_limit=0))
            result = shuttle.solve(instance, time_limit=0, initial=initial)
            self.assertEqual(result, initial)
            self.assertIsNot(result["trips"], initial["trips"])
            for helper in (greedy, reverse, small, optimize):
                helper.assert_not_called()
            self.assertEqual(shuttle.solve(instance, initial=initial), initial)
            small.assert_called_once()
            optimize.assert_not_called()


    def test_shifted_grid_runs_before_the_dispatch_model_uses_the_budget(self):
        try:
            from ortools.sat.python import cp_model
        except ImportError:
            self.skipTest("requires scheduling-craft[cp]")
        self.assertIsNotNone(cp_model)
        instance = dict(
            fleet_size=2, capacity=4, wait_weight=1, ride_weight=1, last_departure=11,
            arrivals=[dict(time=time, counts=[4]) for time in (1, 3, 5, 7, 9, 11)],
            routes=[dict(stops=[0], ride_times=[1], duration=4)],
        )

        def exhausting_model(case, incumbent, deadline, seed):
            while monotonic() < deadline:
                sleep(0.005)
            return incumbent

        with (patch.object(shuttle, "_greedy", return_value=None),
              patch.object(shuttle, "_reverse", return_value=None),
              patch.object(shuttle, "_cp_search", side_effect=exhausting_model)):
            result = shuttle.solve(instance, time_limit=0.5)
        self.assertIsNotNone(result)
        self.assertEqual(shuttle.evaluate(instance, result), 48)

    def test_dispatch_model_stops_building_inside_its_release_reserve(self):
        try:
            from ortools.sat.python import cp_model
        except ImportError:
            self.skipTest("requires scheduling-craft[cp]")
        models = []

        class RecordedModel(cp_model.CpModel):
            def __init__(self):
                super().__init__()
                models.append(self)

        backend = SimpleNamespace(CpModel=RecordedModel, CpSolver=cp_model.CpSolver,
                                  OPTIMAL=cp_model.OPTIMAL, FEASIBLE=cp_model.FEASIBLE)
        instance = dict(
            fleet_size=2, capacity=5, wait_weight=1, ride_weight=2, last_departure=12,
            arrivals=[dict(time=0, counts=[11]), dict(time=4, counts=[4])],
            routes=[dict(stops=[0], ride_times=[1], duration=4)],
        )
        case = shuttle._Case(instance)
        # A frozen clock inside the extraction reserve: a large model built
        # now could not be solved or released before the deadline.
        with (patch.object(shuttle, "_cp_model", return_value=backend),
              patch.object(shuttle, "monotonic", return_value=100.0)):
            self.assertIsNone(shuttle._cp_search(case, None, 100.01, 0))
        self.assertEqual(len(models), 1)
        self.assertEqual(len(models[0].proto.variables), 0)

if __name__ == "__main__":
    unittest.main()
