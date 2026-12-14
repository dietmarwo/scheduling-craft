"""Commit two thermal units and dispatch them across a four-period horizon."""

import scheduling_craft as sc


def example():
    return sc.energy.UnitCommitment(
        generators=[
            dict(minimum_output=20, maximum_output=65, ramp_up=15, ramp_down=16,
                 startup_limit=35, shutdown_limit=37, minimum_up=2, minimum_down=2,
                 initial_duration=2, initial_output=32, no_load_cost=120,
                 production_cost=[dict(width=30, marginal_cost=15),
                                  dict(width=15, marginal_cost=21)],
                 startup_cost=[dict(maximum_downtime=3, cost=250),
                               dict(maximum_downtime=None, cost=450)]),
            dict(minimum_output=8, maximum_output=40, ramp_up=20, ramp_down=20,
                 startup_limit=24, shutdown_limit=28, minimum_up=2, minimum_down=1,
                 initial_duration=-4, initial_output=0, no_load_cost=75,
                 production_cost=[dict(width=32, marginal_cost=28)],
                 startup_cost=[dict(maximum_downtime=None, cost=160)]),
        ],
        demand=[38, 62, 79, 53],
        reserve=[6, 8, 10, 6],
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
    if result.solution is None:
        raise RuntimeError(result.stop_reason)
    audit = sc.check(problem, result.solution)
    assert audit.feasible and audit.objective == result.objective
    print(f"Operating cost {audit.objective:.2f}")
    print(result.solution)
