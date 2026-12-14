"""Load two orders onto a three-period crew."""
import scheduling_craft as sc


def example():
    return sc.project.OrderWindows(
        capacities=[3.0, 6.0, 4.0],
        overtime_cost=2.0,
        orders=[
            dict(work=8.0, release=0, due=1, tardiness_cost=5.0,
                 min_intensity=0.25, max_intensity=0.75),
            dict(work=4.0, release=1, due=2, tardiness_cost=3.0,
                 min_intensity=0.25, max_intensity=0.75),
        ],
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
    if result.solution is not None:
        report = sc.check(problem, result.solution)
        assert report.feasible
        print(report.objective, result.solution["windows"])
