# Weighted completion time

`WeightedCompletion` schedules every job once on parallel machines. Jobs are
available at time zero and run to completion in contiguous machine sequences.
A job contributes its weight multiplied by its completion time.

```python
import scheduling_craft as sc
from scheduling_craft.parallel import WeightedCompletion

problem = WeightedCompletion(
    machines=2,
    processing_times=[[2, 5], [4, 1], [3]],
    weights=[5, 2, 1],
)
result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
if result.solution is not None:
    assert sc.check(problem, result.solution).feasible
    print(result.objective, result.solution["schedule"])
```

Each input row describes one job. A single duration applies to all machines,
and a full row provides one duration per machine. For uniform machines, divide
each job's work by each machine's speed when constructing the rows. Weights and
durations can be zero. The result has one list of zero-based job indices per
machine and can include empty machine lists.

For a fixed assignment, the solver orders each machine by Smith's rule, with
zero-duration jobs first. It compares assignment changes by the net change in
weighted completion time. Small machine pairs can be repartitioned by enumerating
complementary subsets. Larger pairs use job moves and exchanges; with two
machines and 16 to 64 jobs, up to eight bounded restarts follow. Tiny instances
also use a budgeted enumeration over assignments. A checked incumbent can be
passed as `initial` and search may return it when a limit is reached. The solver
does not certify optimality.

The identical and general parallel-machine formulations are described by
[Kowalczyk and Leus](https://doi.org/10.1287/ijoc.2018.0809) and
[Chen and Powell](https://doi.org/10.1287/ijoc.11.1.78).
