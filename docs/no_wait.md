# No-wait flow shop with hard due dates

Use `scheduling_craft.shop.NoWait` when every job visits the same machines in the same order. Each job is available at time zero. Operations have positive integer durations and run without interruption. As soon as one operation finishes, the job starts its next operation. Machines can idle between jobs. Each job's last operation must finish by its due date.

```python
import scheduling_craft as sc

problem = sc.shop.NoWait(
    processing_times=[[3, 6, 5], [4, 5, 2], [1, 4, 5], [3, 2, 5], [7, 5, 1]],
    due_dates=[30, 28, 22, 26, 20],
)
result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
assert result.solution is not None
audit = sc.check(problem, result.solution)
assert audit.feasible and audit.objective == 28

starts = result.solution["start_times"]
completion = [start + sum(row) for start, row in zip(starts, problem.processing_times)]
tardiness = [max(0, end - due) for end, due in zip(completion, problem.due_dates)]
assert tardiness == [0, 0, 0, 0, 0]
print(result.solution["sequence"], completion, audit.objective)
```

The matrix has one row per job and one column per machine in visiting order. The zero-based `sequence` lists the jobs in machine order. The `start_times` list gives first-machine starts indexed by job. Each later start follows by adding the durations of earlier operations in that job. The makespan is the latest completion time. The checker walks all machine operations to verify capacity, sequence order and deadlines, then recomputes makespan from the starts.

For successive jobs `i` and `j`, take the largest difference across machines between the cumulative duration of `i` through a machine and the cumulative duration of `j` before it. That difference is the minimum separation between their first-machine starts. Adding job `j`'s total duration and subtracting job `i`'s gives the increment between their completion times. This is the contribution matrix from Section 3, Equations (1)–(2) of Samarghandi and Behroozi (2017), derived directly from machine non-overlap. [On the exact solution of the no-wait flow shop problem with due date constraints](https://doi.org/10.1016/j.cor.2016.12.013)

The solver tries earliest-due-date dispatch and deadline-filtered insertion. On instances with up to 64 jobs, a bounded beam retains promising partial orders. Relocations try each insertion position, and subset dynamic programming reorders up to eight consecutive jobs within fixed boundaries. The solver returns the best checked schedule found within its budget and accepts a checked initial schedule. A search that returns no schedule may have exhausted its search allowance. The input supports at most 2,048 jobs, 100,000 operations, and 25 million entries in the product of job pairs and machines. Due dates and total processing time must be at most 2⁵³.
