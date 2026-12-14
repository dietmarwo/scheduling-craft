"""Solve a small flexible job shop with optional preemption."""

import scheduling_craft as sc


def example():
    return sc.shop.Flexible(
        machine_count=2,
        preemption_allowed=True,
        jobs=[
            [{"alternatives": [{"machine": 0, "duration": 4}]}],
            [
                {"alternatives": [{"machine": 1, "duration": 1}]},
                {"alternatives": [{"machine": 0, "duration": 1}, {"machine": 1, "duration": 3}]},
                {"alternatives": [{"machine": 1, "duration": 3}]},
            ],
        ],
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
    if result.solution is not None:
        checked = sc.check(problem, result.solution)
        assert checked.feasible
        print(result.solution, checked.objective)
