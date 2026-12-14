# Minimize job completion times on parallel batch machines

Each identical machine has the same capacity. A batch consumes the sum of its members' sizes, starts at or after the latest member release, and runs for the longest member duration. Every job finishes at the end of its batch and contributes that completion time to the objective. Releases, durations, sizes and start times are nonnegative integers. The latest release plus the sum of durations must fit in an unsigned 64-bit integer.

```python
import scheduling_craft as sc

problem = sc.parallel.Batch(
    jobs=[
        {"release": 0, "duration": 2, "size": 2},
        {"release": 0, "duration": 3, "size": 3},
        {"release": 2, "duration": 3, "size": 2},
        {"release": 3, "duration": 2, "size": 2},
        {"release": 1, "duration": 4, "size": 4},
    ],
    machines=2,
    capacity=5,
)
result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
assert result.solution is not None
checked = sc.check(problem, result.solution)
assert checked.feasible
print(result.solution["machines"], checked.objective)
```

The witness contains one ordered list of batches per machine. A batch records its start time and members as zero-based indices into the job list. Empty machine rows and idle time are allowed.

Construction groups jobs by capacity and the completion delay imposed on existing batch members, then assigns batches in earliest-completion order to the first available machine. Search keeps a small pool of schedules from different packing orders. It removes individual jobs or whole batches and reinserts them at positions with low incremental completion cost, allowing splits, merges and changes to machine order. Seeded restarts can accept a small temporary cost increase, while the solver retains the best checked schedule. Very small inputs also receive bounded enumeration. The solver returns the best checked schedule found within the search budget.

This heuristic uses a bounded pool of candidate schedules for the parallel batch problem studied by Ozturk et al. [Paper](https://doi.org/10.1016/j.ejor.2020.03.044)
