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

## Search and comparison tools

See [native flexible search](flexible_native_search.md) for algorithm details, work limits and replay. The [optional CP-SAT control](flexible_cp.md) provides a separate comparison for nonpreemptive instances.
