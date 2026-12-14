"""Provision operators and tools for a deadline-constrained project."""
import scheduling_craft as sc


def example():
    return sc.project.PeakCost(
        durations=[0, 2, 2, 0],
        demands=[[0, 0], [3, 2], [2, 1], [0, 0]],
        lags=[(0, 1, 0), (0, 2, 0), (1, 3, 2), (2, 3, 2)],
        deadline=4,
        costs=[7, 3],
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem, limits=sc.Limits(seconds=1, seed=41))
    assert result.solution is not None
    assert sc.check(problem, result.solution).feasible
    print(f"Provision cost {result.objective} with amounts {result.solution['provision']}")
