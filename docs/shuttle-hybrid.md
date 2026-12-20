# HiGHS shuttle search

**Experimental.** This module is not a replacement for `shuttle.solve`, which
remains the recommended solver, and its interface may change. In development
tests on seven larger archived cases with a 60 second limit it did not lower
cost against an established tuned pipeline (it cost more on all three cases
where both returned clean answers), several runs were stopped by a hard wall
limit, and the full flow LP and MIP reached their time limits on the largest
models. Its wave construction found no plan for 5 of 41 generated
near-saturated cases. Nothing in the package calls it unless you do.

`shuttle_hybrid.solve` accepts the same instance and checked `initial` plan as the shuttle solver. Install the `mip` extra for the HiGHS flow stages. The solver uses the available Python shuttle search when HiGHS cannot be imported.

```python
from scheduling_craft import shuttle, shuttle_hybrid

result = shuttle_hybrid.solve(instance, time_limit=10, seed=0)
if result.solution is not None:
    print(shuttle.evaluate(instance, result.solution), result.lower_bound)
```

Pass `construction_only=True` to return after the first checked plan. An optional `on_improvement(plan)` callback receives a copy of each new checked incumbent and can persist it immediately. `first_feasible` and `last_improvement` measure checked incumbent times from solver entry. Each stage reports its budget, actual wall time and status. Stages that call HiGHS report the solver's requested limit and actual run time. `mip_start_used` reports whether HiGHS accepted an encoded start when one was supplied.

When a shuttle fleet has little spare capacity, the solver first tries grids of synchronized departures using shortest round-trip spacing, extra spacing where the horizon allows it, and shifts toward the departure deadline. On a grid, each release is grouped with the first departure at or after its release time. If each group fits its wave's fleet capacity, the solver packs the waves independently. It chooses integer trip counts with a passenger transportation model and permits several vehicles on the same route. Routes must return before the next departure in the grid, except in the final wave. If the independent waves fail, the solver can build a joint flow restricted to grid departures so passengers can carry over between waves. General flow and the existing shuttle construction can cover routes and times outside these grids.

The full search uses the certified vehicle-flow LP for a bound and the checked construction to start a HiGHS MIP. A restricted MIP on the positive support of the LP is a second source of a starting plan for the existing shuttle search. The result keeps the least expensive plan that passes `shuttle.evaluate`. The lower bound comes from nonnegativity or the certified flow relaxation. Grid restrictions and rounding are used only to obtain feasible plans.

HiGHS runs with one thread. Time limits are cooperative, and solver setup or a backend call can exhaust its allocation. Allow time outside the solve call for process startup and answer publication. Some HiGHS and OR-Tools builds supply incompatible native libraries. The hybrid search loads HiGHS first so that its flow stages can still run when the original shuttle solver's optional CP-SAT backend cannot be imported in the same process. With such builds, calling it disables the CP-SAT stages of later `shuttle.solve` calls in that process; run it in a separate process if you rely on them.
