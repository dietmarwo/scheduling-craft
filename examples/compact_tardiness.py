"""Two machines, no gaps between successive jobs."""
import scheduling_craft as sc


def example():
    return sc.parallel.CompactTardiness(
        jobs=[dict(processing_time=p, weight=w, due_date=d)
              for p, w, d in [(4, 3, 5), (2, 4, 2), (3, 1, 6), (2, 5, 3), (2, 6, 4)]],
        machines=2, horizon=8,
    )


if __name__ == "__main__":
    p = example()
    result = sc.solve(p)
    if result.solution is not None:
        assert sc.check(p, result.solution).feasible
        print(result.objective, result.solution)
