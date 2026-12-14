# Unit commitment

`energy.UnitCommitment` schedules thermal generators on a single bus over equal-length periods. Each period must meet demand exactly and retain enough online nameplate capacity for reserve. Output is ramp-constrained between consecutive periods. Reserve represents available nameplate capacity and has no separate ramp-delivery requirement.

Supply generation limits in power units, ramp limits in power units per modeled transition, and durations in periods. A positive `initial_duration` is the number of periods a unit has already been online. A negative duration describes an offline unit, with `initial_output=0`. Startup and shutdown ramps bound the output of the first and last online periods, respectively. Dwell constraints apply through the last modeled period, so a state can continue beyond the horizon to satisfy a commitment late in the schedule.

Set `no_load_cost` to the charge for a period online at minimum output, including any production cost at that output. Each incremental production segment gives its `width` in power units and its `marginal_cost` per unit of power above minimum for one period. Slopes must be nondecreasing. A startup tier's inclusive `maximum_downtime` counts periods. A final `None` threshold covers every longer outage.

```python
import scheduling_craft as sc

generator = dict(
    minimum_output=10, maximum_output=50,
    ramp_up=15, ramp_down=20, startup_limit=25, shutdown_limit=22,
    minimum_up=2, minimum_down=1, initial_duration=-3, initial_output=0,
    no_load_cost=100,
    production_cost=[dict(width=40, marginal_cost=20)],
    startup_cost=[dict(maximum_downtime=2, cost=80),
                  dict(maximum_downtime=None, cost=200)],
)
problem = sc.energy.UnitCommitment(
    generators=[generator], demand=[20, 30, 14], reserve=[5, 8, 5],
)
result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
if result.solution is not None:
    audit = sc.check(problem, result.solution)
    assert audit.feasible and audit.objective == result.objective
    print(result.solution["online"], result.solution["output"], result.objective)
```

The three generator-major witness matrices are `online`, `output`, and `available`. The native solver tries several commitment priorities and ramp headroom policies. Its local search adds or removes runs of a generator, then balances the affected periods with the remaining online units. It shares the slack of each ramp constraint between neighboring periods so both outputs can change in the same move. It also sweeps the horizon to reoptimize individual periods with their neighboring outputs fixed. The checker recomputes every cost from output and commitment history. Search can return no incumbent when it cannot construct a feasible schedule within the budget.

The optional SciPy backend builds a sparse HiGHS MILP for small horizons and fleets. An initial witness fixes commitment and lets HiGHS reoptimize dispatch. For larger models the backend obtains commitment through native construction before reoptimizing dispatch. Its return value is a checked witness or `None`.

```python
from dataclasses import asdict
from scheduling_craft import dispatch

candidate = dispatch.solve(asdict(problem), seconds=2.0, initial=result.solution)
if candidate is not None:
    assert sc.check(problem, candidate).feasible
```

The ramp and transition model follows standard thermal unit commitment formulations. [Knueven, Ostrowski and Watson, *On Mixed Integer Programming Formulations for the Unit Commitment Problem*](https://doi.org/10.1287/ijoc.2019.0944)
