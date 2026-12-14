# Back-to-back parallel schedules

Every nonempty machine processes jobs from time zero with no gaps. Each job consumes its positive integer processing time and must finish by the horizon. Tardiness is the positive part of completion minus the due date. Multiply it by the job weight and sum over all jobs.

```python
from examples.compact_tardiness import example
import scheduling_craft as sc

problem = example()
r = sc.solve(problem, limits=sc.Limits(seconds=1, seed=41))
if r.solution is not None:
    print(sc.check(problem, r.solution))
```

The model shares its construction, small-instance optimization and suffix moves with [weighted tardiness](weighted_tardiness.md). Its validator also rejects initial idle time and gaps. For larger instances the search selects one contiguous block on each of two machines. For each machine a subset dynamic program prices all selected subsets starting at its fixed prefix completion time. It adds the changed cost of the fixed suffix and discards horizon violations. Complementary subsets partition all selected jobs, and predecessor links recover each internal sequence. Reordering is exact within a completed window. Equal-cost alternatives may diversify the search.

This is a local use of compact subset states inspired by [decision diagram flow formulations](https://doi.org/10.1287/ijoc.2022.0301). No global decision diagram relaxation or dual bound is computed. The repair loop uses at most 12 selected jobs per pair, at most 2,048 trials and an overall job count cap of 512. Beyond that cap the basic solver remains available. A work or time limit can stop the loop earlier.
