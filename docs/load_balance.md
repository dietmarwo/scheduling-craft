# Balance workloads on identical machines

Each job has a positive integer processing time. Machines have the same speed, and every job belongs to exactly one machine. Machine load is the sum of the processing times of its assigned jobs. The objective is the Euclidean norm of the load deviations from their mean, divided by that mean. An empty job list has objective zero.

```python
import scheduling_craft as sc

problem = sc.parallel.LoadBalance(
    processing_times=[11, 8, 8, 7, 5, 4, 2],
    machines=3,
)
limits = sc.Limits(seconds=1.0, seed=41)
baseline = sc.construct(problem, limits=limits, method="lpt")
result = sc.solve(problem, limits=limits, method="subset_sum", initial=baseline.solution)
assert result.solution is not None
checked = sc.check(problem, result.solution)
assert checked.feasible
print(result.solution["assignment"], checked.objective)
```

The witness gives an ordered list of machine rows, each containing zero-based job indices. A row can be empty. Order within a row does not affect the objective. Duplicate processing times still represent separate jobs.

Construction assigns jobs in longest-processing-time order to the least-loaded machine. Improvement minimizes the integer sum of squared loads and uses a subset sum to repartition jobs between two machines. The subset sum targets half the pair's combined load and reconstructs the individual jobs with a predecessor table. Very large targets use single-job moves and swaps; with two machines and 11 to 128 jobs, up to eight bounded restarts follow. Small assignments can use bounded enumeration, and larger searches try seeded three-machine perturbations followed by pair repair. Pairwise optimal splits can still leave room for improvement across more machines. The result gives an independently checked schedule and its objective.

The pair repair adapts the subset-sum approach of Schwerdfeger and Walter. [Paper](https://doi.org/10.1016/j.cor.2016.03.008)

When pair repair stalls, the first four restarts may also select a light machine, a middle machine and a heavy machine. If they hold at most twelve jobs together, a symmetry-pruned branch search considers redistributing those jobs. Other machines remain fixed. A partial search can supply an improvement. The global objective is updated only after restoring a complete assignment. This is a bounded three-machine alternative to the published method.
