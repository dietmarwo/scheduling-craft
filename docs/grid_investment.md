# Grid investment

Use `scheduling_craft.grid_opt.GridInvestment` to plan generation, storage energy, and transmission capacity across zones. Install `scheduling-craft[mip]` for the optional SciPy and HiGHS backend. The `grid_opt.solve` and `grid_opt.check` entry points accept the typed model. Demand arrays use zero-based zone and hour offsets.

Each capacity has an explicit investment increment and retirement limit. Hourly demand is balanced against injections, withdrawals, signed line flows, and capped curtailment. A representative period wraps back to its own first hour. Its weight is distributed equally across its hours. Renewable and emissions policies can apply per period or across the full horizon.

The solver first constructs a feasible plan using constant commitment and ramp-safe generation bands. It then considers rounding an hourly relaxation and reoptimizing operations with the investments fixed. Each returned plan is tested against the complete sparse constraints. The operating and investment cost is returned alongside the witness. The routine can return no incumbent at a time limit and raises a size error before exceeding the configured matrix entry limit. It provides no global optimality guarantee.

See [Grid investment example](../examples/grid_investment.py) and [A Computationally Efficient Benders Decomposition for Energy Systems Planning Problems with Detailed Operations and Time-Coupling Constraints](https://doi.org/10.1287/ijoo.2023.0005).
