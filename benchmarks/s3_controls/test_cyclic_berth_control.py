from dataclasses import replace
from importlib.util import find_spec
from time import perf_counter
from unittest import TestCase, skipUnless

from scheduling_craft.terminal import CyclicBerth

from .campaign import cp_sat
from .test_controls import separate_cp
from .campaign_terminal import cyclic_cost, cyclic_cp
from .cyclic_berth_control import checked_reference


def fixture():
    first = dict(feasible_window=[3, 5], expected_window=[3, 4], time_weight=.15,
                 loading=0., unloading=.4, yard_blocks=0, profiles=[[2, 0]])
    second = dict(feasible_window=[0, 1], expected_window=[0, 1], time_weight=.2,
                  loading=1.3, unloading=.2, yard_blocks=1, profiles=[[0]])
    return CyclicBerth([0, 0, 0, 2], [[.2, .7]], [.2, .8], .13, [first, second])


@skipUnless(find_spec("ortools") is not None, "requires OR-Tools")
class CyclicBerthControl(TestCase):
    @separate_cp
    def test_fractional_cost_and_zero_crane_wraparound(self):
        problem = fixture()
        row = cp_sat(cyclic_cp, problem, perf_counter(), 2.)
        self.assertEqual(row["status"], "OPTIMAL")
        self.assertAlmostEqual(row["objective"], .15 + .13 * (.8*.4 + .2*.2 + .2*1.3))
        placements = row["solution"]["placements"]
        self.assertEqual([p["berth"] for p in placements], [1, 0])
        self.assertEqual(row["solution"]["yard"], [[], [0]])
        self.assertAlmostEqual(cyclic_cost(problem, row["solution"]), row["objective"])
        placements[0]["berth"] = placements[1]["berth"]
        with self.assertRaises(AssertionError):
            cyclic_cost(problem, row["solution"])

    @skipUnless(find_spec("scipy") is not None, "requires SciPy HiGHS")
    @separate_cp
    def test_continuous_cost_fallback_when_integer_scaling_is_unsafe(self):
        problem = replace(fixture(), transport_weight=.12345678901234567)
        row = checked_reference(problem, 3.)
        self.assertEqual(row["reference"], "continuous-cost-highs")
        self.assertEqual(row["status"], 0)
        self.assertAlmostEqual(row["best_bound"], row["objective"])
        self.assertAlmostEqual(row["objective"], .15 + problem.transport_weight * .62)
