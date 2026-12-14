"""Assign vessels and yard blocks across a repeating berth schedule."""
import scheduling_craft as sc


def example():
    return sc.terminal.CyclicBerth(
        crane_capacity=[4] * 8,
        loading_distances=[[2., 9.], [7., 3.], [4., 5.], [6., 4.]],
        unloading_distances=[5., 6.],
        transport_weight=0.02,
        vessels=[
            dict(feasible_window=[5, 10], expected_window=[6, 9], time_weight=12,
                 loading=9, unloading=3, yard_blocks=2, profiles=[[1, 2, 2], [3, 2]]),
            dict(feasible_window=[0, 5], expected_window=[0, 3], time_weight=10,
                 loading=8, unloading=4, yard_blocks=1, profiles=[[2, 1]]),
        ],
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem, limits=sc.Limits(seconds=1, seed=41))
    assert result.solution is not None
    audit = sc.check(problem, result.solution)
    assert audit.feasible
    print(f"Service and transport cost {audit.objective:g}")
    print(result.solution["placements"], result.solution["yard"])
