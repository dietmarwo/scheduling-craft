# Catalogue-route shuttle dispatch

Vehicles share a depot and start ready to depart at time zero. Every departure uses a route from a supplied catalogue, carries at least one passenger, and occupies one vehicle for the route's round-trip duration. Vehicles can operate again at the instant they return. Choose departure times through an inclusive deadline, with returns allowed to run past it.

Passengers arrive in batches, each with counts by destination. A trip can carry any mix of passengers for its route's stops, up to the vehicle's capacity. Every passenger must board after or at their release time. The objective minimizes total passenger waiting time and total passenger riding time, with an integer weight for each. Capacity and queues are checked at departure, and each passenger's ride time comes from the route and destination.

```python
from scheduling_craft import shuttle

instance = {
    "fleet_size": 2,
    "capacity": 4,
    "last_departure": 12,
    "wait_weight": 2,
    "ride_weight": 1,
    "arrivals": [{"time": 0, "counts": [5, 1]}, {"time": 5, "counts": [0, 3]}],
    "routes": [
        {"stops": [0], "ride_times": [2], "duration": 4},
        {"stops": [0, 1], "ride_times": [2, 4], "duration": 6},
    ],
}
solution = shuttle.solve(instance, time_limit=1.0, seed=0)
if solution is not None:
    print(solution["trips"], shuttle.evaluate(instance, solution))
```

Counts vectors share a common length. Stop identifiers are nonnegative integers indexing the vectors, and stops without demand may appear in a route. Each route lists distinct stops and one nonnegative ride time per stop, no longer than the positive round-trip duration. Time and counts use integers.

Each returned trip has integer `vehicle`, `departure` and `route` fields and a `board` list aligned with the route's stops. Vehicle identifiers and route indices are zero-based. The solution also contains an integer `objective_value`. `evaluate` checks fleet occupancy, queues, boarding counts and the reported value. Invalid input or a rejected plan raises `ValueError`.

The Python solver tries forward and backward construction and uses exact release/return event search on small instances as time allows. Every feasible schedule can be left-shifted along its individual vehicle paths without increasing waiting cost, so the small search only needs these events. Installing `scheduling-craft[cp]` enables an additional single-worker CP-SAT optimization over candidate dispatch times. Its queue balances carry unboarded passengers between releases, and fleet balances limit overlapping route intervals. The candidate set can be reduced on large instances. The solver returns `None` when it has no feasible witness, including when the time limit expires; `None` alone does not prove infeasibility. The time limit is cooperative, so a call can finish a few tens of milliseconds late; keep a margin under a hard limit. Importing OR-Tools for the first time takes about 0.2 seconds, and CP-SAT is skipped when too little time remains for it, so import `ortools.sat.python.cp_model` before calling `solve` with a short limit.
