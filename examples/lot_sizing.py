"""Plan fractional production with setup carryover."""
import scheduling_craft as sc


def example():
    return sc.project.LotSizing(
        demands=[[0.25, 0.5], [0.5, 0.25]],
        holding_costs=[2.0, 3.0],
        minimum_lots=[0.25, 0.75],
        production_limits=[[1.0, 1.0], [1.0, 1.0]],
        machines=[
            {
                "periods": [
                    {"capacity": 2.0, "processing_times": [1.0, 1.0], "setup_limits": [2, 2]},
                    {"capacity": 2.0, "processing_times": [1.0, 1.0], "setup_limits": [2, 2]},
                ],
                "setup_times": [[0.0, 0.5], [0.5, 0.0]],
                "setup_costs": [[0.0, 2.0], [2.0, 0.0]],
            }
        ],
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
    if result.solution is not None:
        report = sc.check(problem, result.solution)
        assert report.feasible
        print(report.objective, result.solution["machines"])
