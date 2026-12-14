# Minimize total weighted tardiness

Jobs run without interruption from integer start times on identical machines. Each job is available at time zero. Processing times are positive, weights are nonnegative, and due dates may be any signed integer. All jobs must finish by the supplied hard horizon. A job's penalty is its weight times the positive part of its completion time minus its due date.

```python
import scheduling_craft as sc

problem = sc.parallel.WeightedTardiness(
    jobs=[
        {"processing_time": 4, "weight": 3, "due_date": 4},
        {"processing_time": 2, "weight": 2, "due_date": 3},
        {"processing_time": 3, "weight": 1, "due_date": 5},
        {"processing_time": 5, "weight": 4, "due_date": 7},
    ],
    machines=2,
    horizon=8,
)
result = sc.solve(problem, limits=sc.Limits(seconds=1.0))
assert result.solution is not None
checked = sc.check(problem, result.solution)
assert checked.feasible
print(result.solution["schedule"], checked.objective)
```

Each schedule row contains a machine's jobs in chronological order. A job entry has a zero-based `job` index and a nonnegative integer `start_time`. The checker accepts idle gaps and permits a job to finish exactly at its due date or the horizon. The constructor uses compact rows because advancing a job cannot increase its weighted tardiness.

The solver combines load-based packing with apparent tardiness cost dispatch. It improves machine orders by relocating or exchanging jobs and recomputing the affected suffixes. Bounded subset dynamic programming can optimize small instances or repartition two short machine sequences. A tight horizon may leave the solver without a feasible witness within its limits.

Oliveira et al. describe time-indexed formulations and branch-cut-and-price for this problem. [Paper](https://doi.org/10.1287/ijoc.2018.0854)
