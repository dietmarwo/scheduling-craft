"""Choose investments for a thermal fleet and battery with cyclic dispatch."""

from scheduling_craft import grid_opt


def example():
    grid = grid_opt
    return grid.ClusterInvestment(
        demand=[[4, 10, 7, 3]],
        period_hours=4,
        period_weights=[365],
        resources=[
            grid.Resource(
                0, grid.Capacity(8, 8, 4, 25, 6), [1] * 4, 2,
                minimum_output=0.2, ramp_up=0.8, ramp_down=0.8,
                emissions=0.3, commitment=grid.Commitment(4, 2, 2, 0.5),
            ),
            grid.Resource(
                0, grid.Capacity(2, 3, 1, 15, 3), [1] * 4, 0.01,
                storage=grid.Storage(grid.Capacity(4, 6, 1, 5), 2, 4, 0.9, 0.9, 0.001),
            ),
            grid.Resource(
                0, grid.Capacity(0, 8, 1, 10, 1), [0.7, 1, 0.3, 0],
                0, renewable=True,
            ),
        ],
        policy=grid.Policy(emissions_limit=0.12, emissions_penalty=60),
    )


if __name__ == "__main__":
    problem = example()
    result = grid_opt.solve(problem)
    if result is None:
        raise SystemExit("No plan found")
    print(f"Annual cost: {grid_opt.check(problem, result['solution']):,.2f}")
