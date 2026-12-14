"""Optional backend checks against hand-computed thermal schedules."""

from dataclasses import asdict
from importlib.util import find_spec
import unittest

import scheduling_craft as sc
from scheduling_craft import dispatch


@unittest.skipUnless(find_spec("scipy") is not None, "SciPy optional backend is missing")
class UnitCommitmentDispatchTest(unittest.TestCase):
    def test_startup_cost_uses_most_recent_downtime(self):
        generator = dict(
            minimum_output=1.0,
            maximum_output=3.0,
            ramp_up=1.0,
            ramp_down=1.0,
            startup_limit=2.0,
            shutdown_limit=2.0,
            minimum_up=1,
            minimum_down=1,
            initial_duration=-1,
            initial_output=0.0,
            no_load_cost=4.0,
            production_cost=[dict(width=2.0, marginal_cost=2.0)],
            startup_cost=[
                dict(maximum_downtime=1, cost=50.0),
                dict(maximum_downtime=None, cost=-4.0),
            ],
        )
        problem = sc.energy.UnitCommitment(
            generators=[generator], demand=[2.0, 0.0, 2.0], reserve=[1.0, 0.0, 1.0]
        )
        solution = dispatch.solve(asdict(problem), seconds=4.0)
        assert solution is not None
        assert solution["online"] == [[True, False, True]]
        assert abs(sc.check(problem, solution).objective - 112.0) < 1e-8


    def test_fixed_commitment_redispatch_improves_the_initial_dispatch(self):
        generator = dict(
            minimum_output=1.0,
            maximum_output=5.0,
            ramp_up=4.0,
            ramp_down=4.0,
            startup_limit=5.0,
            shutdown_limit=5.0,
            minimum_up=2,
            minimum_down=1,
            initial_duration=1,
            initial_output=2.0,
            no_load_cost=4.0,
            production_cost=[dict(width=4.0, marginal_cost=2.0)],
            startup_cost=[],
        )
        expensive = {**generator, "production_cost": [dict(width=4.0, marginal_cost=8.0)]}
        problem = sc.energy.UnitCommitment(
            generators=[generator, expensive], demand=[6.0], reserve=[1.0]
        )
        initial = {"online": [[True], [True]], "output": [[1.0], [5.0]], "available": [[5.0], [5.0]]}
        assert abs(sc.check(problem, initial).objective - 40.0) < 1e-8
        solution = dispatch.solve(asdict(problem), seconds=4.0, initial=initial)
        assert solution is not None
        assert solution["online"] == initial["online"]
        assert abs(sc.check(problem, solution).objective - 16.0) < 1e-8
