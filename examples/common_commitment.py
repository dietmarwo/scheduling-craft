"""Share a thermal commitment between two demand and reserve forecasts."""

import scheduling_craft as sc


def example():
    return sc.energy.CommonCommitment(
        units=[
            dict(min_power=10, max_power=60, min_up=2, min_down=2,
                 ramp_up=15, ramp_down=18, startup_ramp=35, shutdown_ramp=24,
                 operating_cost=70, variable_cost=12, startup_costs=[40, 55, 70]),
            dict(min_power=4, max_power=30, min_up=1, min_down=1,
                 ramp_up=12, ramp_down=10, startup_ramp=20, shutdown_ramp=15,
                 operating_cost=42, variable_cost=19, startup_costs=[20, 24, 27]),
        ],
        scenarios=[
            dict(probability=0.7, demand=[28, 40, 27], reserve=[6, 10, 9]),
            dict(probability=0.3, demand=[37, 56, 33], reserve=[7, 7, 8]),
        ],
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem)
    assert result.solution is not None
    audit = sc.check(problem, result.solution)
    assert audit.feasible and audit.objective == result.objective
    print(f"Expected cost {audit.objective:.2f}")
