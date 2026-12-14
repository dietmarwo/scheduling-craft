"""Solve a three-machine no-wait flow shop with deadlines."""
import scheduling_craft as sc


def example():
    return sc.shop.NoWait(
        processing_times=[[3, 6, 5], [4, 5, 2], [1, 4, 5], [3, 2, 5], [7, 5, 1]],
        due_dates=[30, 28, 22, 26, 20],
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
    assert result.solution is not None
    audit = sc.check(problem, result.solution)
    assert audit.feasible and audit.objective == 28
    starts = result.solution["start_times"]
    completions = [start + sum(row) for start, row in zip(starts, problem.processing_times)]
    print(result.solution["sequence"], completions, audit.objective)
