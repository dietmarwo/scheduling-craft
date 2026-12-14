"""Assign orders to workshops before processing times are known."""
import scheduling_craft as sc


def example():
    return sc.scenario.ScenarioAssignment(
        capacities=[3, 4],
        demands=[[3, 2, 1], [2, 2, 3]],
        release_times=[0, 1, 2],
        scenarios=[
            {"probability": 0.4, "durations": [[2, 5, 3], [7, 2, 4]]},
            {"probability": 0.6, "durations": [[8, 2, 5], [3, 5, 2]]},
        ],
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
    assert result.solution is not None
    audit = sc.check(problem, result.solution)
    assert audit.feasible
    print(f"Expected makespan {audit.objective:g}")
    print(result.solution["assignment"])
