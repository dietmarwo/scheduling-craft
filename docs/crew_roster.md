# Aircrew rostering

`roster.CrewRoster` assigns each person a chronological sequence of pairing indices and minimizes uncovered pairing minutes. Pairings can require multiple people and may carry aircraft, visa, early-departure, and cross-base restrictions. Fixed activities are part of the schedule for every legality check. The checker caps flight minutes using both the monthly total and the previous period's carry-in. A pairing is charged to the rolling period by its departure day because the input uses aggregate flight minutes.

Calendar times are integer minutes with day zero at Monday 00:00. Complete weekly rest-start windows must each receive a rest. A partial final week whose latest start is beyond the horizon is handled by the next planning period. `rest_tail_minutes` supplies the available post-horizon time for eligible rests to finish. A weekly rest can be extended to satisfy the monthly rest requirement. Seven days of fixed nonflight activity reduce the extension by twelve hours. Maximal idle intervals of the weekly minimum length and fixed leave qualify as breaks for the work-spread limit. A reserve block constrains the next pairing's departure unless qualifying rest intervenes. Fixed activities are immutable.

The solver greedily fills more costly shortages first. It checks each insertion against the whole personal roster and tries replacements and two-person exchanges when simple insertions stall. A feasible initial solution is retained when improvement is unavailable. This is a heuristic. A difficult instance can still have substantial uncovered demand.

[Gamache, Soumis, Marquis and Desrosiers, A Column Generation Approach for Large-Scale Aircrew Rostering Problems](https://doi.org/10.1287/opre.47.2.247)
