"""Assign timed trips to home depots with limited fleets."""
import scheduling_craft as sc


def example():
    return sc.transit.DepotRoutes(
        trips=[{"start": 10, "end": 20}, {"start": 20, "end": 30}, {"start": 22, "end": 29}],
        depots=[
            {"capacity": 1, "pull_out": [2, 4, 6], "pull_in": [3, 4, None]},
            {"capacity": 1, "pull_out": [5, 3, 2], "pull_in": [2, 4, 2]},
        ],
        connections=[{"from": 0, "to": 1, "cost": 1}, {"from": 0, "to": 2, "cost": 2}],
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
    if result.solution is not None:
        checked = sc.check(problem, result.solution)
        assert checked.feasible
        print(result.solution["routes"], checked.objective)
