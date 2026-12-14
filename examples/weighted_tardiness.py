"""Schedule independent jobs with due dates on two identical machines."""
import scheduling_craft as sc


def example():
    return sc.parallel.WeightedTardiness(
        jobs=[
            {"processing_time": 4, "weight": 3, "due_date": 4},
            {"processing_time": 2, "weight": 2, "due_date": 3},
            {"processing_time": 3, "weight": 1, "due_date": 5},
            {"processing_time": 5, "weight": 4, "due_date": 7},
        ],
        machines=2,
        horizon=8,
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
    assert result.solution is not None
    audit = sc.check(problem, result.solution)
    assert audit.feasible
    print(f"Total weighted tardiness {audit.objective:g}")
    print(result.solution["schedule"])
