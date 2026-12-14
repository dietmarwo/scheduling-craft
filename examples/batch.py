"""Schedule jobs on identical batch machines."""
import scheduling_craft as sc


def example():
    return sc.parallel.Batch(
        jobs=[
            {"release": 0, "duration": 2, "size": 2},
            {"release": 0, "duration": 3, "size": 3},
            {"release": 2, "duration": 3, "size": 2},
            {"release": 3, "duration": 2, "size": 2},
            {"release": 1, "duration": 4, "size": 4},
        ],
        machines=2,
        capacity=5,
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
    assert result.solution is not None
    audit = sc.check(problem, result.solution)
    assert audit.feasible
    print(f"Sum of job completion times {audit.objective:g}")
    for index, row in enumerate(result.solution["machines"]):
        print(f"Machine {index} {row}")
