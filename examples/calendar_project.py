"""Schedule a short project with a shared calendar allowance."""
import scheduling_craft as sc


def example():
    return sc.project.CalendarProject(
        durations=[0, 2, 1, 0],
        lags=[(0, 1, 0), (1, 2, 1), (2, 1, -1), (2, 3, 1)],
        deadline=5,
        resources=[{"periods": [1, 4], "capacity": 0, "demands": [0, 1, 1, 0]}],
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem, limits=sc.Limits(seconds=1, seed=41))
    assert result.solution is not None
    assert sc.check(problem, result.solution).feasible
    print(f"Project end {result.objective} with starts {result.solution['start_times']}")
