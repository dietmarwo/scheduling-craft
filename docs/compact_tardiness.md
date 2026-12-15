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

## Experimental single-machine search

For one machine and a horizon equal to the sum of the processing times, use
`parallel::compact_tardiness::solve_one_machine_beam` in Rust, or the opt-in
Python module. The regular `solve` method uses the existing policy.

```python
import scheduling_craft as sc
from scheduling_craft.tardiness_beam import solve

jobs = [
    dict(processing_time=1 + j % 6, weight=1 + j % 5, due_date=5 + j)
    for j in range(24)
]
problem = sc.parallel.CompactTardiness(jobs, 1, sum(j["processing_time"] for j in jobs))
result = solve(problem, limits=sc.Limits(seconds=1))
if result.solution is not None:
    print(result.objective, result.beam.optimal, sc.check(problem, result.solution))
```

The beam starts from the existing checked solver. It chooses the last job in
each remaining subset, charging that job's tardiness at the sum of the
remaining processing times. Two suffixes with the same remaining set have
the same remaining problem, so the cheaper suffix suffices. If an available
last job finishes by its due date, placing it last cannot make the earlier
jobs finish later. Likewise, when one job is no longer, due no later, and
weighted no less than another job, a nonworsening optimum orders it first.
Equal job parameters use a consistent index order.

Small instances use the dense subset table. For 19–128 jobs, the beam widens
between passes from 32 states per layer, under an internal 64 MiB cap for
state and predecessor vectors and the caller's usual time and work limits.
A larger instance returns the base solver's result. The default lower bound
prices each remaining job at its earliest individual completion. Set
`bound="zero"` in Python to use zero. An optimality flag means the dense
table completed, the objective is provably minimal at zero, the sequence is
unique, or the beam accounted for every possible improvement by exploration,
dominance or a lower bound. The recorded objective is an exact integer.

A shorter horizon returns no feasible schedule. A longer horizon is
rejected with an error (`ValueError` in Python). A warm start must pass the compact
schedule checker. Python takes one worker and accepts the shared cancellation
token. Diagnostics include expanded states, peak beam vector bytes, width,
number of passes and the first time a beam path matched or improved on the
initial objective, when observed. Cancellation and deadlines are cooperative.
Before each layer sort the search estimates the time needed to sort and
return the incumbent. If this allowance no longer fits, `beam.time_guard`
is true. This early return preserves the current solution and provides no
new proof. Leave additional time for scheduling delays and output.

The offline `benchmarks/tardiness_beam.py` driver compares checked results
with the original solver and the DIDPPy CABS control.

**Measured** at one second against DIDPPy 0.11.1 (CABS), recorded when the
search was added. On 60 generated cases with 24–40 jobs the beam was better
once and equal 59 times; it proved all 60 optimal, DIDPPy 58. On 75
OR-Library instances with 40, 50 and 100 jobs it was better 46 times and
equal 29 times; it proved 35, DIDPPy 24. It matched every objective that
DIDPPy proved. A beam objective without `beam.optimal` is not a proof.
