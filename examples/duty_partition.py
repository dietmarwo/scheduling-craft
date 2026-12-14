"""Choose compatible bus duties from a supplied pool."""
import scheduling_craft as sc


def example():
    return sc.roster.DutyPartition(
        trip_count=4,
        duties=[
            {"trips": [0, 2], "cost": 1.15},
            {"trips": [1, 3], "cost": 1.25},
            {"trips": [0, 1], "cost": 0.85},
            {"trips": [2, 3], "cost": 1.1},
            {"trips": [2], "cost": 0.9},
            {"trips": [3], "cost": 0.8},
        ],
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
    if result.solution is not None:
        checked = sc.check(problem, result.solution)
        assert checked.feasible
        print(result.solution["selected_duties"], checked.objective)
