# Personal roster

`roster.PersonalRoster` assigns a shift and skill to every worked nurse-day.
Both solution grids use zero-based indices and contain null entries on every
day off. The checker requires the complete grids and verifies both the shift
and the skill before recounting staffing. The `coverage` field selects
`penalized` shortfalls, a hard `minimum`, or `exact` staffing.

Problem rules apply to each nurse. A nurse's own rules apply in addition to
those shared rules. A rule can constrain total assignments from a shift group,
the length of a shift-group run, total or consecutive worked weekends, identical
shifts within a weekend, or consecutive forbidden shift patterns. A null
shift denotes rest in a shift group or pattern. A null penalty makes a rule
hard. Finite upper penalties apply per unit above the limit. The lower penalty
for a short run applies once unless `short_per_unit` is set. The checker
exempts runs touching a horizon boundary from lower run bounds.

For penalized coverage, the solver prices skill assignments against the current
staffing shortfalls and searches a bounded set of legal shift prefixes for each
nurse. Under hard coverage it seeds the schedule by matching each day's demand
slots to nurses and tries exchanges that preserve shift-skill totals. The
matching uses exactly the required numbers even when extra staffing is allowed.
Coupled hard rules can make this seed fail even when the full problem admits
a roster. Neither search certifies optimality.

Run `python examples/personal_roster.py` for an example with two skills.
The path-based formulation is related to [A dedicated pricing algorithm to
solve a large family of nurse scheduling problems with branch-and-price](https://doi.org/10.1287/ijoc.2023.0019).
