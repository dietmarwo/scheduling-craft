# Lock and quay service

`terminal.LockQuay` assigns ships to ordered lockages or to individual berth
queues. Each ship supplies an arrival time, dimensions, a transshipment penalty,
permitted mooring neighbors and one handling time per berth. A null handling
time rules out that berth. A false `lock_allowed` rules out the lock.

A lockage certificate gives each ship continuous coordinates and a mooring
choice. Wall moorings touch the boundary. Ship-to-ship moorings require
side contact and containment within the neighbor's length. Touching rectangles
may share a boundary. The checker checks all pairs, rejects reciprocal moorings
and recomputes all delays from the lockage times and berth orders.

The default `flow_time` objective uses service completion minus ship arrival
for both modes, plus transshipment penalties. The `position_weighted`
objective uses the weighted berth expression from the mathematical formulation.
For each berth order position `r` starting at zero it adds
`(number_of_ships - r + 1) * (handling + idle) + berth_open - arrival`.
Both objectives use the earliest feasible berth service times.

The construction searches service modes, lockage groupings and berth
assignments. It orders berth queues by arrival and uses a bounded geometric
search for same-lockage placements. Search may leave some feasible groupings or
queue orders unexplored.

[Paper](https://doi.org/10.1016/j.ejor.2019.03.010)
