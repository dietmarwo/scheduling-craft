"""Minimize weighted completion time on two unrelated machines."""
import scheduling_craft as sc
from scheduling_craft.parallel import WeightedCompletion


def example() -> WeightedCompletion:
    return WeightedCompletion(
        machines=2,
        processing_times=[[2, 5], [4, 1], [3]],
        weights=[5, 2, 1],
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
    if result.solution is not None:
        checked = sc.check(problem, result.solution)
        assert checked.feasible
        print(checked.objective, result.solution)
