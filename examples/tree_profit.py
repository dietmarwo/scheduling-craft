"""Choose generation and commitment on a branching price forecast."""

import scheduling_craft as sc


def example():
    return sc.energy.TreeProfit(
        nodes=[
            dict(parent=None, probability=1.0, price=18.0),
            dict(parent=0, probability=0.6, price=32.0),
            dict(parent=0, probability=0.4, price=4.0),
            dict(parent=1, probability=0.6, price=37.0),
            dict(parent=2, probability=0.4, price=12.0),
        ],
        min_power=12, max_power=45, ramp_up=12, ramp_down=9,
        min_up=2, min_down=2, startup_cost=35, shutdown_cost=15,
        operating_cost=40, variable_cost=11,
        fuel_segments=[dict(slope=14, intercept=-90)],
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem)
    assert result.solution is not None
    audit = sc.check(problem, result.solution)
    assert audit.feasible and audit.objective == result.objective
    print(f"Expected profit {audit.objective:.2f}")
