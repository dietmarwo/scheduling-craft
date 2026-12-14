"""Choose firm generation and interconnection expansion over two cycles."""

from scheduling_craft import grid_opt


def example():
    grid = grid_opt
    return grid.GridInvestment(
        demand=[[5, 9, 8, 6, 7, 10], [6, 6, 7, 5, 8, 7]],
        period_hours=3,
        period_weights=[90, 120],
        resources=[
            grid.Resource(0, grid.Capacity(4, 6, 2, 12, 2), [1] * 6, 6),
            grid.Resource(1, grid.Capacity(3, 9, 1, 15, 3), [1] * 6, 7),
            grid.Resource(
                0, grid.Capacity(0, 8, 1, 8, 1), [0, 0.9, 0.4, 0.2, 0.9, 0.1],
                0, renewable=True,
            ),
        ],
        lines=[grid.Line(0, 1, grid.Capacity(1, 4, 1, 2, can_retire=False))],
        curtailments=[grid.Curtailment(1, 0.1, 100)],
        policy=grid.Policy(renewable_share=0.08, renewable_penalty=60, per_period=True),
    )


if __name__ == "__main__":
    problem = example()
    result = grid_opt.solve(problem)
    if result is None:
        raise SystemExit("No plan found")
    print(f"Annual cost: {grid_opt.check(problem, result['solution']):,.2f}")
