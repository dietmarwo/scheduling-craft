# Nurse scheduling

Run `python examples/nurse_scheduling.py` from the repository root after installing
the package. The example schedules three nurses over a week. Each day requires
one nurse with skill 0 on shift 0. The clinic also prefers one nurse with skill 1
on shift 1 on three days. A nurse cannot take shift 0 immediately after shift 1.

The example's `example()` function returns a `roster.NurseScheduling` problem.
`solve` returns a roster and its penalty when it finds one. `check` independently
recounts each skill assignment and recomputes the penalty.

```python
from examples.nurse_scheduling import example
import scheduling_craft as sc

problem = example()
result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
if result.solution is not None:
    audit = sc.check(problem, result.solution)
    assert audit.feasible and audit.objective == result.objective
    for daily_assignment in result.solution["assignments"][0]:
        print(daily_assignment)
```

`demand[day][shift][skill]` supplies a hard `minimum` and a soft `optimal` count.
`assignments[nurse][day]` is either `None` for time off or a dictionary with
integer `shift` and `skill` indices. All indices start at zero. The hard rules
enforce minimum coverage, skill eligibility and forbidden shift successions.
Weights control penalties for the optimal staffing shortfall, shift
preferences, work and rest sequences, total worked days and weekends.

Consecutive-day penalties use windows. Each day above the maximum run length
adds one unit. For a run beginning on day $d$, each known day of a different
status before $d$ plus the minimum run length also adds one unit. For example,
with a three-day minimum work sequence, a work day followed by a day off and a
work day incurs one unit for the first start. The same window rule applies to
rest sequences and sequences of one shift. The horizon end contributes only
observed days. Optional nurse `history` lists earlier shifts and days off,
oldest first. History informs successive shifts and window boundaries.
Coverage, total work and weekends count only the planning horizon.
`first_weekday` defaults to Monday (0). The weekend rules count complete
Saturday–Sunday pairs within that horizon.

Construction assigns mandatory day-shift-skill slots via augmenting-path
matching. Its candidate ordering favors continuity and balances work over the
horizon. Extra assignments can cover demand above the hard minimum. Improvement
replaces short rotations and exchanges blocks between two nurses. Each move
checks succession across both boundaries, preserves minimum coverage and
recomputes the affected nurses' penalties. A bounded search can return a
feasible result without proving optimality, or exhaust its budget without
finding a feasible roster. A checked roster can also initialize `improve`
for a further search.

The rotation neighborhood is informed by decomposition and local search in
nurse rostering. [Legrain, Omer and Rosat (2020)](https://doi.org/10.1007/s12532-019-00172-4)
and [Rahimian, Akartunalı and Levine (2017)](https://doi.org/10.1016/j.ejor.2016.09.030).
