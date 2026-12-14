"""Pack jobs subject to both minimum and maximum separations."""
import scheduling_craft as sc


def example():
    return sc.project.LagPacking(
        weights=[4, 3, 2], capacity=6, horizon=6, bins_per_period=1,
        arcs=[
            {"from": 3, "to": 0, "lag": 3},
            {"from": 0, "to": 1, "lag": 2},
            {"from": 1, "to": 0, "lag": -2},
            {"from": 1, "to": 4, "lag": 1},
        ],
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
    assert result.solution is not None
    audit = sc.check(problem, result.solution)
    assert audit.feasible
    print(f"Occupied bin-periods {audit.objective:g}")
    print(result.solution["placements"])
