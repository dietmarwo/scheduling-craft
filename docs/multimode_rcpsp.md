# Multi-mode resource-constrained project scheduling

Use `project.MultimodeRCPSP` to choose one mode and one integer start for each job across projects that share resources. In each project, finish-to-start precedences form a directed acyclic graph with one source and one sink. Include both endpoints as jobs with zero duration and zero demands. The project release applies to every job, and all job, project, and mode references use zero-based indices.

Renewable demands apply on the half-open interval from start to finish. Nonrenewable demands add up over the entire schedule, including any zero-duration job that consumes material. Jobs run uninterrupted. The solver minimizes the sum of project completion times above their release-adjusted critical paths, calculated with each job's shortest mode. Among schedules with the same sum, it prefers the earliest latest project completion. The checked objective reports total delay and the solution carries the makespan separately.

The example gives one job an alternative mode that takes one period longer and frees the shared crew for a second project. The two modes can yield the same total delay, with the crew-free mode reducing the makespan from five periods to four. Run the [complete example](../examples/multimode_rcpsp.py) from the repository root after installing the package.

```python
from runpy import run_path

import scheduling_craft as sc

problem = run_path("examples/multimode_rcpsp.py")["example"]()
result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
if result.solution is not None:
    checked = sc.check(problem, result.solution)
    assert checked.feasible
    print(checked.objective, result.solution["makespan"])
```

The solver constructs feasible mode choices by pricing and repairing nonrenewable demand. It places jobs at their earliest feasible starts using precedence-ready priorities and a renewable resource profile. It varies modes and priorities across restarts and can branch over choices on small instances within the search budget. A finite search budget can leave a feasible solution undiscovered or end the search before the best schedule is found.

The schedule generation schemes follow the serial and parallel approaches of [Kolisch (1996)](https://doi.org/10.1016/0377-2217(95)00357-6). For a study of preprocessing and bounds for multi-mode models, see [Araujo et al. (2020)](https://doi.org/10.1016/j.cor.2019.104782).
