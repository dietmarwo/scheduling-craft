# Capacitated lot sizing

`project.LotSizing` schedules fractional production on nonidentical
machines over a finite horizon. Demands and production limits are indexed
by item and period. Setup matrices are indexed by the previous and next
item on a given machine. Each machine period supplies its time capacity,
processing times, and per-item setup limits. A zero setup limit excludes
the item in that period, including as an opening setup state.

A schedule gives each machine's initial item and its ordered lots in each
period. Each period starts with the previous period's closing state.
Opening states count toward the period's setup limits. Whenever the
state changes, production must reach the new item's minimum lot size
before another changeover or the end of the horizon. A run can continue
across a period boundary. The checker tracks demand and accumulated stock,
machine time, setup limits, and minimum lots. Ending inventory must clear
all production. The objective charges inventory held between periods and
each actual changeover.

Construction fills current demand by inserting lots into compatible
machine routes, then uses available capacity to meet selected future
demand. Search diversifies the batches through restarts and improves
machine-period routes with reorderings and lot merges. Each candidate
is checked through the affected setup states and all inventory balances.
Setup times and costs need not obey a triangle inequality. The search
uses heuristics and can miss feasible plans on tight instances or plans
that require additional intermediate setups.

Reference: [Hybrid matheuristics to solve the integrated lot sizing and scheduling problem on parallel machines with sequence-dependent and non-triangular setup](https://doi.org/10.1016/j.ejor.2021.03.050).

With the optional `lot-sizing-search` feature, the solver can build
a second start when the first construction has no witness. It allocates
targets backwards from each deadline, prioritizes scarce compatible
capacity, and reserves setup time as it builds machine paths. A joint
quantity model enforces minimum runs, shared limits, inventory balance
and terminal stock. A failed quantity solve can redirect the start
search around an unmet deadline. All starts pass the schedule checker.

The independent reference fallback example takes a JSON instance with
the fields accepted by `LotSizing`. It uses HiGHS only when the native
probe returns without a witness and passes a checked reference start
back through the public `initial` argument.

```bash
python -m benchmarks.s3_controls.lot_warm_start problem.json --seconds 5
```

The fallback first seeks feasibility with at most two visit slots per
machine and period. This restriction limits switching. It produces no
global bound, and a failed attempt leaves feasibility open. When time
remains after a miss, the worker tries the complete visit-slot model.
The checker computes the original setup and holding cost before native
improvement. This optional example requires a separate HiGHS process.
