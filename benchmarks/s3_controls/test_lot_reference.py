"""Run with python -m unittest benchmarks.s3_controls.test_lot_reference."""
from copy import deepcopy
import unittest
from importlib.util import find_spec

from .lot_cases import generate_cases
from .lot_reference import check, construct_start, solve_reference, tiny_oracle


def carry_fixture():
    # Machine 0 must make item 1 early. Its switched run remains active
    # through an idle period and reaches the minimum only in period 2.
    m0 = dict(periods=[
        dict(capacity=1.5, processing_times=[1, 1], setup_limits=[1, 1]),
        dict(capacity=0, processing_times=[1, 1], setup_limits=[0, 1]),
        dict(capacity=0.5, processing_times=[1, 1], setup_limits=[0, 1]),
    ], setup_costs=[[0, 2], [3, 0]], setup_times=[[0, 0.5], [0.75, 0]])
    m1 = dict(periods=[
        dict(capacity=0.5, processing_times=[1, 1], setup_limits=[1, 0]),
        dict(capacity=0.5, processing_times=[1, 1], setup_limits=[1, 0]),
        dict(capacity=0, processing_times=[1, 1], setup_limits=[1, 0]),
    ], setup_costs=[[0, 4], [3, 0]], setup_times=[[0, 0.5], [0.75, 0]])
    problem = dict(demands=[[1, 0.5, 0], [0.5, 0, 0.5]],
                   production_limits=[[1, 0.5, 0], [0.5, 0, 0.5]],
                   holding_costs=[3, 2], minimum_lots=[2, 1], machines=[m0, m1])
    plan = dict(machines=[
        dict(initial_item=0, periods=[
            [dict(item=0, quantity=0.5), dict(item=1, quantity=0.5)], [],
            [dict(item=1, quantity=0.5)]]),
        dict(initial_item=0, periods=[
            [dict(item=0, quantity=0.5)], [dict(item=0, quantity=0.5)], []]),
    ])
    return problem, plan


class WitnessTests(unittest.TestCase):
    def test_dimensions_ids_and_quantity(self):
        problem, plan = carry_fixture()
        edits = [
            (("machines",), [], "machine count"),
            (("machines", 0, "periods"), [], "period count"),
            (("machines", 0, "initial_item"), 2, "initial item"),
            (("machines", 0, "initial_item"), 0.0, "initial item"),
            (("machines", 0, "periods", 0, 0, "item"), True, "lot item"),
            (("machines", 0, "periods", 0, 0, "item"), -1, "lot item"),
        ]
        for quantity in (-1, float("nan"), float("inf"), "0.5", True):
            edits.append((("machines", 0, "periods", 0, 0, "quantity"), quantity,
                          "lot quantity"))
        for keys, value, message in edits:
            with self.subTest(keys=keys, value=value):
                candidate = deepcopy(plan)
                target = candidate
                for key in keys[:-1]:
                    target = target[key]
                target[keys[-1]] = value
                with self.assertRaisesRegex(ValueError, message):
                    check(problem, candidate)

    def test_constraints_reject_isolated_changes(self):
        edits = [
            (("machines", 0, "periods", 1, "setup_limits", 1), 0, "opening"),
            (("machines", 0, "periods", 0, "setup_limits", 1), 0, "setup count"),
            (("machines", 0, "setup_times", 0, 1), 0.51, "capacity"),
            (("machines", 0, "periods", 0, "processing_times", 0), 1.01, "capacity"),
            (("minimum_lots", 1), 1.01, "final minimum"),
            (("production_limits", 0, 0), 0.99, "shared production"),
            (("demands", 0, 0), 1.01, "negative stock"),
            (("demands", 1, 2), 0.49, "terminal stock"),
        ]
        for keys, value, message in edits:
            with self.subTest(keys=keys):
                problem, plan = carry_fixture()
                target = problem
                for key in keys[:-1]:
                    target = target[key]
                target[keys[-1]] = value
                with self.assertRaisesRegex(ValueError, message):
                    check(problem, plan)

    def test_mid_horizon_minimum_rejects_return_switch(self):
        problem, plan = carry_fixture()
        problem["machines"][0]["periods"][1] = dict(
            capacity=2, processing_times=[1, 1], setup_limits=[1, 1])
        plan["machines"][0]["periods"][1] = [dict(item=0, quantity=0)]
        with self.assertRaisesRegex(ValueError, "minimum run before switch"):
            check(problem, plan)

    def test_tolerance(self):
        problem, plan = carry_fixture()
        problem["machines"][0]["periods"][0]["capacity"] -= 0.5e-7
        self.assertAlmostEqual(check(problem, plan), 2)
        problem["machines"][0]["periods"][0]["capacity"] -= 1e-7
        with self.assertRaisesRegex(ValueError, "capacity"):
            check(problem, plan)

    def test_generated_panel(self):
        cases = generate_cases()
        self.assertEqual(len({case["id"] for case in cases}), 72)
        for label in ("development", "confirmation"):
            for tight in (False, True):
                self.assertEqual(sum(case["split"] == label and case["tight"] == tight
                                     for case in cases), 18)
        for case in cases:
            with self.subTest(case=case["id"]):
                self.assertGreaterEqual(check(case["instance"], case["planted"]), 0)


@unittest.skipUnless(find_spec("highspy") and find_spec("numpy"), "requires highspy and numpy")
class ReferenceTests(unittest.TestCase):
    def agree(self, problem, objective, planted=None):
        for reference in (tiny_oracle(problem), solve_reference(problem, planted=planted)):
            self.assertEqual(reference["status"], "proved" if objective is not None else "infeasible")
            if objective is not None:
                self.assertAlmostEqual(reference["objective"], objective)
                self.assertAlmostEqual(reference["lower_bound"], objective)
                self.assertAlmostEqual(check(problem, reference["solution"]), objective)

    def test_restricted_start_never_certifies_the_model(self):
        problem, _ = carry_fixture()
        miss = construct_start(problem, time_limit=5, max_slots=1)
        self.assertEqual(miss["status"], "unresolved")
        self.assertIsNone(miss["solution"])
        hit = construct_start(problem, time_limit=5)
        self.assertEqual(hit["status"], "witness")
        self.assertAlmostEqual(check(problem, hit["solution"]), hit["objective"])
        self.assertIsNone(hit["lower_bound"])
        self.assertIsNone(hit["absolute_gap"])

    def test_shared_production_and_idle_carry(self):
        problem, plan = carry_fixture()
        self.agree(problem, 2, plan)
        problem["machines"][0]["setup_costs"][0][1] = 7
        self.agree(problem, 7)

    def test_shared_inventory_prebuild_quantity(self):
        problem, plan = carry_fixture()
        # Move machine 1's second lot to period 0. The shared inventory
        # must hold precisely 0.5 of item 0 at the first period close.
        problem["production_limits"][0][0] = 1.5
        problem["machines"][1]["periods"][0]["capacity"] = 1
        problem["machines"][1]["periods"][1]["capacity"] = 0
        plan["machines"][1]["periods"][0][0]["quantity"] = 1
        plan["machines"][1]["periods"][1] = []
        self.agree(problem, 3.5, plan)

    def test_impossible_production(self):
        problem, _ = carry_fixture()
        problem["production_limits"][0][0] = 0.75
        self.agree(problem, None)

    def test_repeated_setup_and_zero_processing(self):
        # The idle opening period pins item 0. Item 1 has to be visited
        # and then left in period 1. Its zero rate permits positive
        # production without consuming run time.
        problem = dict(demands=[[0, 0, 0.25], [0, 0.5, 0]], holding_costs=[1, 1],
                       minimum_lots=[0.25, 0.5], production_limits=[[0, 0, 1], [0, 1, 0]],
                       machines=[dict(setup_times=[[0, 0.25], [0.25, 0]],
                                      setup_costs=[[0, 1], [2, 0]], periods=[
                           dict(capacity=0, processing_times=[1, 1], setup_limits=[1, 0]),
                           dict(capacity=0.5, processing_times=[1, 0], setup_limits=[2, 1]),
                           dict(capacity=0.25, processing_times=[1, 1], setup_limits=[1, 0])])])
        self.agree(problem, 3)
        problem["machines"][0]["periods"][1]["setup_limits"][0] = 1
        self.agree(problem, None)

    def test_interrupted_reference_keeps_checked_incumbent(self):
        problem, plan = carry_fixture()
        result = solve_reference(problem, time_limit=0, planted=plan)
        self.assertAlmostEqual(result["objective"], 2)
        self.assertGreaterEqual(result["absolute_gap"], 0)
        self.assertLessEqual(result["lower_bound"], result["objective"])
        self.assertEqual(tiny_oracle(problem, time_limit=0)["status"], "time")


if __name__ == "__main__":
    unittest.main()
