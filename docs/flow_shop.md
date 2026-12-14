# Permutation flow shop

Every job visits the machines in array order. All jobs are available at time zero, follow one common permutation, and can wait between machines. Each machine handles one operation at a time, with no preemption. A machine flagged `no_idle` can delay its first start. Each later job on that machine must start as soon as its predecessor in the permutation finishes.

Supply a rectangular `processing_times` matrix with one row per job and one column per machine. Durations are nonnegative integers in a common time unit. Supply one Boolean flag per machine. The solver minimizes makespan, the final completion on the last machine.

```python
import scheduling_craft as sc

problem = sc.shop.FlowShop(
    processing_times=[[4, 3, 1], [2, 2, 5], [1, 6, 1], [2, 1, 3]],
    no_idle=[False, True, False],
)
result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))

if result.solution is not None:
    audit = sc.check(problem, result.solution)
    assert audit.feasible and audit.objective == result.objective
    order = result.solution["permutation"]
    completions = result.solution["completion_times"]
    print(order, completions, audit.objective)
```

The permutation contains zero-based job indices. Completion times have one row per machine, with columns in permutation order. `sc.check` validates the provided completion times and computes the makespan directly from them.

The solver first evaluates the supplied permutation or job index order. It then constructs a permutation by inserting jobs in descending order of total processing time. Iterated greedy search removes several jobs from the current permutation and reinserts them where they give the best makespan. Each evaluated permutation starts regular machines as early as possible and delays the entire block on a no-idle machine until every operation respects its upstream completion time. The fixed-permutation evaluation is exact. The search is heuristic and returns the best feasible schedule found within the limit.

The search draws on the mixed no-idle iterated greedy method of [Pan and Ruiz (2014)](https://doi.org/10.1016/j.omega.2013.10.002).
