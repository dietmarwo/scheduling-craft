# Choose duties from a supplied pool

Use `roster.DutyPartition` when your feasible duties are already enumerated. Each
duty names the zero-based trips it covers and has a finite, nonnegative cost.
A selection must cover every trip exactly once. Generate your duty pool using
your service times, transfer rules and shift limits before solving.

```python
import scheduling_craft as sc

problem = sc.roster.DutyPartition(
    trip_count=4,
    duties=[
        {"trips": [0, 2], "cost": 1.15},
        {"trips": [1, 3], "cost": 1.25},
        {"trips": [0, 1], "cost": 0.85},
        {"trips": [2, 3], "cost": 1.1},
        {"trips": [3], "cost": 0.8},
    ],
)

result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
if result.solution is not None:
    checked = sc.check(problem, result.solution)
    assert checked.feasible
    print(result.solution["selected_duties"], round(checked.objective, 2))
```

`selected_duties` uses the original duty-list positions. `check` counts the trips
covered by those duties and recomputes their total cost. A trip can appear in
several candidate duties, but its index may appear only once within any duty.

The native search uses sparse trip-to-duty lists. It constructs a cover using
cost per trip and singleton completion where available. With gaps in singleton
coverage, it can backtrack over supplied duties. It branches on the trip with
the fewest compatible choices on problems with up to 48 trips. On larger
instances, it repeatedly releases the duties that overlap a candidate duty and
repartitions up to 64 freed trips under the work budget. A bounded run can
finish without finding a cover, and the result carries no global optimality
proof.

## Compare optional backends

Both comparison backends accept the same problem data and an optional checked
selection as a warm start. The HiGHS control uses one thread and disables
presolve to make time limits more predictable on wide duty pools. Install
`scheduling-craft[mip]` for HiGHS. The LP-IP-Craft control requires an
`lp-ip-craft` version with `PartitionSnapshot` and `solve_partition`. It also
accepts a JSON policy as `policy=` when you want to compare a custom repair
strategy.

```python
from dataclasses import asdict
from scheduling_craft.duty_mip import solve as solve_highs, solve_lp_ip

candidate = solve_highs(asdict(problem), 1.0, initial=result.solution)
if candidate is not None:
    assert sc.check(problem, candidate).feasible

candidate = solve_lp_ip(asdict(problem), 1.0, initial=result.solution)
if candidate is not None:
    assert sc.check(problem, candidate).feasible
```

The finite-pool formulation is described in [A Unified Column Generation and
Elimination Method for Solving Large-Scale Set Partitioning
Problems](https://arxiv.org/abs/2503.16652). [Column Generation with Dynamic Duty
Selection for Railway Crew Rescheduling](https://doi.org/10.1287/trsc.1100.0322)
describes related work on choosing which duty columns to consider during a
search.

Repeated local repairs index duties by their first trip and precheck their last trip before inspecting the full member list. A duty wholly inside the released set must pass both tests. The index skips duties longer than the 64-trip neighborhood cap. The complete supplied pool is still used during initial construction and validation.
