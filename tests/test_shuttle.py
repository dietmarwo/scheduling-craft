import copy
import unittest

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


if __name__ == "__main__":
    unittest.main()
