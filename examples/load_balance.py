"""Redistribute integer workloads on identical machines."""
import scheduling_craft as sc


def example():
    return sc.parallel.LoadBalance(
        processing_times=[11, 8, 8, 7, 5, 4, 2], machines=3,
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
    assert result.solution is not None
    audit = sc.check(problem, result.solution)
    assert audit.feasible
    print(f"Normalized deviation {audit.objective:.6g}")
    print(result.solution["assignment"])
