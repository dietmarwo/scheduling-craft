# Flexible job shop

Use `scheduling_craft.shop.Flexible` for jobs with fixed operation order and a choice of machines per operation. The selected machine determines the integer processing duration. All jobs are available at time zero. Each machine processes at most one operation at a time, and an operation can start once its predecessor finishes. The objective is the latest job completion time, measured in elapsed units from zero.

```python
import scheduling_craft as sc

problem = sc.shop.Flexible(
    machine_count=2,
    preemption_allowed=True,
    jobs=[
        [{"alternatives": [{"machine": 0, "duration": 4}]}],
        [
            {"alternatives": [{"machine": 1, "duration": 1}]},
            {"alternatives": [{"machine": 0, "duration": 1}, {"machine": 1, "duration": 3}]},
            {"alternatives": [{"machine": 1, "duration": 3}]},
        ],
    ],
)

result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
if result.solution is not None:
    checked = sc.check(problem, result.solution)
    assert checked.feasible
    print(result.solution["jobs"], checked.objective)
```

The solution nests placements by job and operation, in input order. A placement has one zero-based `machine` index and a list of `fragments` with integer `start` and `end` fields. Each fragment covers `[start, end)`. A placement with fragments `[0, 1)` and `[2, 5)` processes four units and finishes at time 5. The checker requires the exact processing duration of the selected machine. Fragments must be ordered and disjoint, and gaps require `preemption_allowed=True`. All fragments of an operation use its selected machine.

The solver builds a contiguous schedule in job precedence order and searches over operation priorities and machine choices. When preemption is enabled, it can free a small group of operations on a critical machine and reschedule them by earliest deadline. The fixed placements determine the neighborhood's release times, deadlines and blocked machine intervals. The search is heuristic and can retain a checked starting schedule. Instances support up to 20,000 operations, 20,000 machines, and 250,000 machine alternatives. [Juvin, Houssin and Lopez, Logic-based Benders decomposition for the preemptive Flexible Job-Shop Scheduling Problem](https://doi.org/10.1016/j.cor.2023.106156)

## Longer time limits

For nonpreemptive instances the search stops at a valid lower bound, at the
time limit or at the work limit. The default `max_moves` of one million often
comes first: on generated shops with 12 jobs of five operations on five
machines it ended the search after one to four seconds, whatever the time
limit, with `stop_reason == "work_limit"`. Raise the work cap with the time,
for example `sc.Limits(seconds=9.0, max_moves=20_000_000)`.

## Measured results

Recorded when the nonpreemptive search was added: Linux x86-64, CPython 3.12,
one CPU per run, seed 41. Every schedule passed the checker and an
independent makespan replay. Shorter is better.

| Comparison | Time | Cases | Mean makespan | Shorter / equal / longer |
|---|---:|---:|---:|---:|
| Previous native solver, restarted within the time | 3 s | 96 generated | 4.44% shorter | 89 / 6 / 1 |
| PyJobShop 0.0.9 (OR-Tools CP-SAT) | 3 s | 96 generated | 15.85% shorter | 70 / 9 / 17 |
| PyJobShop 0.0.9 | 3 s | 8 public | 7.95% shorter | 4 / 3 / 1 |
| PyJobShop 0.0.9, `max_moves=20_000_000` | 9.5 s | 96 generated | 0.01% shorter | 18 / 43 / 35 |

The public cases are Brandimarte and Fattahi instances. In the 9.5-second
set, 4 machines with 8 jobs averaged 0.04% longer than PyJobShop, 5 machines
with 12 jobs 1.17% longer and 6 machines with 18 jobs 1.24% shorter. For the
five-machine family the [CP-SAT control](flexible_cp.md) matched PyJobShop on
96 further cases (mean 0.03% shorter). No result covers preemptive jobs.

## Search and comparison tools

See [native flexible search](flexible_native_search.md) for algorithm details, work limits and replay. The [optional CP-SAT control](flexible_cp.md) provides a separate comparison for nonpreemptive instances.
