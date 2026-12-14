"""Assign vessels to berths with shift-based crane profiles."""
import scheduling_craft as sc


def example():
    return sc.terminal.CraneProfile(
        horizon=12,
        steps_per_shift=3,
        crane_capacity=3,
        berth_windows=[[0, 12], [0, 12]],
        vessels=[
            dict(start_window=[1, 5], preferred_berth=0, preferred_start=2,
                 profiles=[[2, 1], [3]]),
            dict(start_window=[2, 8], preferred_berth=1, preferred_start=4,
                 profiles=[[2], [1, 1]]),
        ],
        berth_weight=3,
        time_weight=1,
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem, limits=sc.Limits(seconds=1, seed=41))
    assert result.solution is not None
    audit = sc.check(problem, result.solution)
    assert audit.feasible
    print(f"Weighted deviation cost {audit.objective:g}")
    print(result.solution["placements"])
