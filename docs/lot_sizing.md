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

## Interpreting work and failed starts

With `lot-sizing-search`, the version 2 move counter includes a charge
before each simplex pivot, as well as outer moves. A historical move cap can
therefore stop at a different restart. A fallback attempt receives one eighth
of the remaining time and one eighth of the remaining work, but at least 2,048
work units while the caller has them, so a small cap still allows one guarded
quantity solve. Under a fixed move cap, single results can be worse than with
0.2.0, because pivots now consume the enumeration and reoptimization shares: on
72 generated cases at 100,000 moves, 4 of 184 runs where both found a schedule. Time-only limits (`max_moves=None`) are not affected. A single solve
also retains its
2,048-pivot guard. A timeout, size guard, numeric failure or incomplete
enumeration leaves the affected paths unresolved. An infeasible quantity
model only rules out that particular setup path.

If the fallback start still fails at trial 384 and at least 65,536 moves
remain, instances with up to two machines, six items and twelve periods get
one bounded setup-prefix beam (trace event 26 with phase 6), limited to one
quarter of the remaining time and work. Partial paths only require a feasible
quantity solution. Full paths optimize the quantity cost and pass the original
checker. Construction stops at the first checked witness. Optimization can
compare up to eight more final paths within the same share. Beam failure
leaves feasibility unresolved.

The improvement walk retains up to 16 quantity results for identical setup
paths in the current problem. A hit costs one move. Interrupted solves and
numerical failures do not enter the cache. New pivots retain their normal
work charge. A different path or a new solve cannot use an old optimum.

The constructor can revisit an early demand shortfall using an earlier
period, a different machine or a setup carried over idle time. The cache
of rejected paths is local to an attempt. Every accepted schedule passes
the original checker. A supplied start is an incumbent. It does not
restore a previous random search state.

Trace entries are `[work, event, a, b]`. The preview contains the first
32 entries. The hash and count cover the complete sequence.

| Event | Values |
|---|---|
| 20 | Accounting version and reserved zero |
| 21–22 | Existing failure code followed by detailed reason and trial or phase |
| 23 | Quantity outcome, with 6 for work, 7 for time and 8 for cancellation |
| 24–25 | Tableau rows and columns, then phase I and II pivot counts |
| 26–28 | Search phase, repair duplicate flag and checked gain |
| 29–31 | Missing constructions and rejections, final trial and stop, cost bits and work since last gain |
| 32 | Quantity cache hit, entry index and reserved zero |

In the example, the short native probe remains a checked fallback while
the main native search starts from the original seed. Only a separately
checked reference witness becomes an explicit warm start. The
`reference_diagnostic` field is null if the worker was skipped. Otherwise
it includes elapsed time, worker status, exit information and available
checker decisions. A failed optional step leaves the remaining time for
native recovery when cleanup succeeds. The worker and native search
never run concurrently.
