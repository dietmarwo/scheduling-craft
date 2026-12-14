"""Balance station workloads with precedence and station windows."""
import scheduling_craft as sc


def example():
    return sc.project.LineBalance(
        processing_times=[4, 3, 4, 2], stations=2, cycle_time=10,
        precedence=[[0, 1], [1, 2]],
        station_windows=[[0, 0], [0, 1], [1, 1], [0, 1]],
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
    assert result.solution is not None
    audit = sc.check(problem, result.solution)
    assert audit.feasible
    print(f"Largest idle time {audit.objective:g}")
    print(result.solution["assignment"])
