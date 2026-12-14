"""Schedule four jobs through a line with a continuous middle machine."""

import scheduling_craft as sc


def example() -> sc.shop.FlowShop:
    return sc.shop.FlowShop(
        processing_times=[[4, 3, 1], [2, 2, 5], [1, 6, 1], [2, 1, 3]],
        no_idle=[False, True, False],
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
    if result.solution is None:
        raise SystemExit("No schedule found.")
    audit = sc.check(problem, result.solution)
    assert audit.feasible
    assert audit.objective == result.objective
    print(f"Makespan = {audit.objective}")
    print(f"Job permutation = {result.solution['permutation']}")
    print(f"Completion times by machine = {result.solution['completion_times']}")
