# Fixed-route job shop

Use `scheduling_craft.shop.JobShop` when each job has an ordered list of operations and each operation requires one specified machine for its full processing time. Each machine handles one operation at a time. Jobs can visit the same machine more than once and can use different subsets of machines.

The input uses zero-based machine indices and integer time units. Each job has a nonnegative release date, a due date and a positive weight. Operations have positive durations. The objective is the sum of each job's weight multiplied by the positive part of its completion time minus its due date.

```python
import scheduling_craft as sc

problem = sc.shop.JobShop(
    machine_count=2,
    jobs=[
        {
            "release_date": 0,
            "due_date": 6,
            "weight": 1,
            "operations": [
                {"machine": 0, "duration": 3},
                {"machine": 1, "duration": 4},
            ],
        },
        {
            "release_date": 1,
            "due_date": 5,
            "weight": 4,
            "operations": [
                {"machine": 1, "duration": 2},
                {"machine": 0, "duration": 3},
            ],
        },
    ],
)

result = sc.solve(problem, limits=sc.Limits(seconds=0.2, seed=41))
if result.solution is not None:
    audit = sc.check(problem, result.solution)
    assert audit.feasible
    print(result.solution["starts"], audit.objective)
```

The rows of `starts` follow the jobs in the problem, and each entry follows that job's operation order. The checker derives completion times and objective from those starts.

The native solver first dispatches whole job routes in priority order to produce a feasible schedule. Additional randomized constructions vary the job priority and the choice of operations competing for a machine. Local search follows tight precedence paths back from late jobs and tries adjacent swaps and insertions on those machines. A topological pass discards machine orders that introduce cycles and computes the earliest start times in every feasible order. It evaluates weighted tardiness across all jobs after each trial. The heuristic returns the best checked schedule found within its budget and can use a checked initial schedule. It supports up to 20,000 operations. [Bierwirth and Kuhpfahl, Extended GRASP for weighted job-shop tardiness](https://doi.org/10.1016/j.ejor.2017.03.030)

For an independent model, install `ortools` and call `scheduling_craft.shop_cp.solve(problem_dict, seconds=2.0)` with a dictionary containing the same `machine_count` and `jobs` fields. The control uses interval variables, machine no-overlap constraints and the same weighted tardiness objective. It returns a checked start-time witness when it finds a schedule. CP-SAT requires all model coefficients and bounds to fit its integer representation. [OR-Tools job shop guide](https://developers.google.com/optimization/scheduling/job_shop)

The control launches a fresh Python interpreter to isolate OR-Tools from other native libraries such as highspy. Its time allowance covers CP-SAT search. Process startup, imports, model creation and audit add wall time. The parent has a separate timeout of the search allowance plus 30 seconds to catch a stuck worker. Reserve an application-specific margin for a hard deadline.
