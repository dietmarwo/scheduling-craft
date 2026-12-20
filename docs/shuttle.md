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

Pass a feasible plan as the keyword argument `initial` to start from its cost. The solver checks the plan, raises `ValueError` for an invalid plan, and retains a checked plan if search times out or the optional backend fails. A valid initial plan can also be returned with a zero time limit.

The Python solver tries forward and backward construction and uses exact release/return event search on small instances as time allows. Every feasible schedule can be left-shifted along its individual vehicle paths without increasing waiting cost, so the small search only needs these events. Installing `scheduling-craft[cp]` enables two more searches. One tries to pack each batch of released riders into synchronized departures to find a feasible plan, first on a grid that starts at the first release and then, when the span to the last departure is not a whole number of shortest round trips, on a grid that ends at the last departure. The other uses a single-worker CP-SAT model with queue and fleet balances over candidate dispatch times, including the departure windows implied by tight fleet capacity. Both grids run before this model, which can use most of the remaining time. The candidate set can be reduced on large instances. While time remains and no plan has passed the checker, the solver continues trying new forward and backward constructions after those model attempts.

The solver returns `None` when it has no feasible witness, including when the time limit expires. `None` alone does not prove infeasibility. The time limit is cooperative, so a call may finish slightly late; on instances with hundreds of riders and routes, CP-SAT can overrun its own limit by a tenth of a second or more on a busy machine. Keep a margin under a hard limit. Importing OR-Tools for the first time takes about 0.2 seconds, and CP-SAT is skipped when too little time remains for it, so import `ortools.sat.python.cp_model` before calling `solve` with a short limit.

### Optional HiGHS vehicle flow

Use `scheduling_craft.shuttle_flow` with the same input and plan dictionaries.
Preparing a model uses NumPy and SciPy. Solving uses HiGHS with one thread.
For LP certificates, install LP-IP-Craft alongside the `mip` extra.
In a process with other HiGHS calls, configure the first HiGHS solve with one
thread so the shared scheduler matches the shuttle flow configuration.
Some highspy and OR-Tools builds cannot both be loaded into one process.
There, `shuttle_flow` cannot be used after CP-SAT was imported, and
`shuttle.solve` skips its CP-SAT stages after highspy was imported.

```python
from scheduling_craft import shuttle_flow

model = shuttle_flow.build(instance, seconds=2)
if model is not None:
    bound = shuttle_flow.relax(model, seconds=5, method="ipm")
    dispatch = shuttle_flow.solve(model, seconds=20, initial=solution)
    print(bound.lower_bound, dispatch.solution)
```

The model sends vehicles around timed route arcs and carries idle vehicles over
between departure and return events. Each stop has an inventory of released,
unboarded passengers that must reach zero. Boarding is bounded by the number
of vehicles on each route arc, with at least one passenger per trip. The
objective charges each boarded passenger for departure and ride time, with the
fixed release-time cost subtracted.

The default reductions preserve the integer optimum.

- A route can replace another if it returns no later, covers all demanded stops
  on the other route, and has no higher weighted ride cost at those stops.
  Riders use the corresponding boarding positions on the replacement route.
- Assign each stop's riders to the original plan's trips in release order and
  left-shift each vehicle's trips. The first trip then departs at a rider
  release, and each later trip departs at the latest release among its riders
  or at the vehicle's return. This preserves feasibility and can only reduce
  wait cost. The model includes the entire closure of release times under
  route returns through the last departure.
- A departure can only be used if some passenger has arrived for a stop on its
  route. The model also discards a route and time when even the maximum number
  of trips before and after it on that vehicle, and the maximum on every other
  vehicle, cannot serve the demand at vehicle capacity. These maxima assume
  the shortest retained route.

With `reduction="none"`, the model includes all routes and integer departure
minutes with any eligible passengers. With `time_step > 1`, departure and
release minutes round down to time buckets and route durations round down to
whole buckets. Each original vehicle path fits in the shortened bucket
timeline and each rider boards in or after their release bucket. The charged
waiting cost for a rider uses the start of their departure bucket, with a
zero floor when the rider boards in their release bucket. The queue balance
and correction rows enforce this floor while minimizing over which riders
leave in the bucket. Every original plan still maps to a point with no higher
cost. The coarse model is
available for LP bounds. Explicit `departures` give a restricted LP or MIP
without certification for the full dispatch problem.

For wide route catalogues, `group_routes=True` projects the LP onto one
synthetic route per duration. Each class serves the union of the stops visited
by its routes and charges the cheapest ride to each stop. An original trip
maps to its duration class with unchanged timing and no higher boarding cost.
This relaxation can be combined with time buckets and supports certificates.

`relax` uses the LP-IP-Craft outward-rounded dual bound and rounds it up to the
next integer, since every checked plan has integer cost. The independent
minimum riding cost remains available when the LP supplies no certificate.
`solve` can encode a checked incumbent as a MIP start and returns the best
checked plan seen. `round_result` can try the positive departure support of an
LP solution as a restricted integer model. Results include the assigned
HiGHS time, observed solver wall time and solver overrun.
