# From a user schedule to a checked result

Start with the installed wheel. Jobs, machines and periods are zero based unless the model guide specifies otherwise. A feasibility result certifies the encoded constraints only. Keep the job identifiers stable across updates.

## Keep a known schedule

```python
import scheduling_craft as sc

problem = sc.parallel.LoadBalance([8, 7, 6, 5, 4], 2)
plan = {"assignment": [[0, 1, 2], [3, 4]]}
before = sc.check(problem, plan)
assert before.feasible
result = sc.improve(problem, plan, limits=sc.Limits(seconds=1, max_moves=10000))
after = sc.check(problem, result.solution)
assert after.feasible and after.objective == result.objective <= before.objective
assert sc.improve(problem, plan, limits=sc.Limits(seconds=0)).solution == plan
print(before.objective, after.objective, result.stop_reason)
```

When due dates matter, switch to [weighted tardiness](weighted_tardiness.md). A job of weight 3 ending two periods late costs 6. The hard horizon still applies to every job. A valid user schedule includes start times for each machine. A missing incumbent means that bounded search found no checked solution. Use an outer watchdog around input parsing, solve and output for a strict wall limit.

## Choose a time or work budget

Use `sc.Limits(seconds=5, max_moves=None)` to let search run without a work
cap. Seconds must be finite and nonnegative. A search can end before the
deadline when its own stopping criteria are met. Check `result.stop_reason`
for `"time_limit"` or `"completed"`. The number of search steps reached by
the deadline can vary across time-only runs. Use an integer work cap and
generous time when you need reproducible trace hashes.

## Choose the right shop constraint

Consider a job finishing on machine A at time 3 and starting on B at 5. The two-period wait violates [no-wait](no_wait.md). A gap on A before the next job is allowed there. On a [no-idle machine](flow_shop.md), the next job must start on A at 3, while the job finishing at 3 may queue at B. The relevant adjacency is between successive operations of the same job for no-wait and successive jobs on the same machine for no-idle.

## Choose a resource model

Two one-hour activities each require three workers. Overlap needs six workers at peak. Serial execution needs three. Both schedules use six worker-hours. Use [peak cost](peak_cost.md) to buy capacity against the largest simultaneous demand. In a [multimode project](multimode_rcpsp.md) a nonrenewable budget charges the selected mode once per activity, regardless of timing. A budget of five cannot cover two modes that each consume three nonrenewable units.

## Select an installation

The base wheel exposes every model in `sc.capabilities()`. See the examples for project schedules, duties, rosters, transit, terminals and thermal units. Duty selection assumes columns already obey the applicable work rules. The transit routines model the depot and transfer rules described by their individual guides. A scenario model shares first-stage choices and may respond separately to each realized scenario.

| Extra | Explicit operation |
|---|---|
| None | Native solve, construct, improve and check. Robust appointments has a limited native constructor for directly certifiable witnesses. |
| cp | Optional OR-Tools job shop control |
| mip | SciPy or HiGHS dispatch, duty selection, robust appointment LP search, grid and cluster investments, multistage expansion and coupled gas and power |
| Separate LP-IP-craft build | Optional partition comparison when its partition API is available |
| Separate fcmaes environment | Offline policy experiments only |

The four Python energy entry points are lazy imports. See their examples for return types and use their specific check routines. Experimental capabilities have separate qualification records. The public benchmark replay, application-specific encodings and checker dependencies belong outside this source tree.
