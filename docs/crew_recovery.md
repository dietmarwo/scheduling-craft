# Railway crew recovery

`roster.CrewRecovery` selects an ordered completion for each original duty. Tasks and stations use zero-based indices. The checker derives transfer feasibility, taxi use, and the final return from the selected tasks. It charges the fixed duty change, newly assigned tasks, new consecutive task transfers, one charge for any taxi use in the duty, and cancellation penalties for tasks with no operator. Duplicate coverage earns the cancellation savings only once.

A completion normally ends at the original base. When `allow_relief_release` is enabled on a duty, the checker permits release at its final station if the selected path ends away from base and has no timely direct taxi return. Taxi connections use the supplied direction. Times are integer minutes. Operational meal breaks, train passenger repositioning, and additional overtime or short-connection charges are outside this model.

The solver starts with valid original completions when available. It prices a single duty using a shortest path in chronological task order. The last task and taxi-use flag determine the future transitions and charges. The original route is priced separately because it can avoid the duty-change charge. It repeatedly updates one duty against task coverage from all other duties. Each completed pricing pass is exact for its given coverage rewards. The resulting joint assignment has no global optimality guarantee.

[Potthoff, Huisman and Desaulniers, Column Generation with Dynamic Duty Selection for Railway Crew Rescheduling](https://doi.org/10.1287/trsc.1100.0322)
