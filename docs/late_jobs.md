# Total weight of late jobs

`LateJobs` minimizes the total weight of jobs that miss their due dates. It
reports machine sequences of on-time jobs starting at time zero. Every omitted
job contributes its weight once to the objective, regardless of the amount of
lateness.

```python
import scheduling_craft as sc
from scheduling_craft.parallel import LateJobs

speeds = [1, 2]
problem = LateJobs(
    machines=len(speeds),
    processing_times=[[work / speed for speed in speeds] for work in [3, 5, 3, 2]],
    weights=[5, 8, 2, 4],
    due_dates=[2, 3, 3, 2],
)
result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
if result.solution is not None:
    assert sc.check(problem, result.solution).feasible
    print(result.objective, result.solution["schedule"])
```

Use a single duration in a job's row when it is common to all machines. A full
row gives the duration on each machine and can contain fractional values. The
witness uses zero-based job indices. A job completed at its due date is on time.

The constructor places jobs in earliest-due-date order. Search improves the
selected subsets using a bounded knapsack frontier per machine and can rebuild
several machine sequences to move jobs between them. The frontier uses elapsed
time and the weight of jobs completed on time. Its cap can discard candidate
subsets, so the returned objective carries no optimality certificate.

[Chen and Powell](https://doi.org/10.1287/ijoc.11.1.78) describe both weighted
late jobs and weighted completion on identical, uniform and unrelated machines.
