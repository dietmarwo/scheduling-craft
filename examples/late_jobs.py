"""Select on-time subsets on two machines with different speeds."""
import scheduling_craft as sc
from scheduling_craft.parallel import LateJobs


def example() -> LateJobs:
    speeds = [1, 2]
    return LateJobs(
        machines=len(speeds),
        processing_times=[[work / speed for speed in speeds] for work in [3, 5, 3, 2]],
        weights=[5, 8, 2, 4],
        due_dates=[2, 3, 3, 2],
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
    if result.solution is not None:
        checked = sc.check(problem, result.solution)
        assert checked.feasible
        print(checked.objective, result.solution)
