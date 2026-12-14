"""Assign two flights to carousels without crossing a peak threshold."""
import scheduling_craft as sc


def example():
    return sc.terminal.Baggage(
        periods=6, carousels=[dict(stations=2, parking=4, belt=8)],
        flights=[
            dict(earliest=0, latest=1, end=4, containers=1,
                 arrivals=[3, 3, 0, 0], station_bounds=[[1, 1]]),
            dict(earliest=1, latest=2, end=6, containers=2,
                 arrivals=[1, 3, 4, 0, 0], station_bounds=[[1, 2]]),
        ],
        storage_capacity=[10] * 6, depletion_rate=2, depletion_offset=1,
        working_rate=3, peaks=[[1, 4]], target=0.5, thresholds=[0.1, 0.25],
        penalties=[1, 4],
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
    assert result.solution is not None
    audit = sc.check(problem, result.solution)
    assert audit.feasible
    print(f"Peak utilization penalty {audit.objective:g}")
