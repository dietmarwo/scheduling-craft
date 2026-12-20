"""Experimental opt-in HiGHS construction and optimization for shuttle fleets.

Not a replacement for :func:`scheduling_craft.shuttle.solve`, which remains the
recommended solver; see ``docs/shuttle-hybrid.md`` for its measured limits.
"""

from __future__ import annotations

from collections import defaultdict
from collections.abc import Callable
from copy import deepcopy
from dataclasses import dataclass, field
from heapq import heappop, heappush
from math import isfinite
from time import monotonic

from . import shuttle


@dataclass(frozen=True)
class StageTiming:
    """Wall clock timings in seconds, measured from entry to :func:`solve`."""

    stage: str
    started: float
    elapsed: float
    budget: float
    status: str
    solver_elapsed: float | None = None
    solver_limit: float | None = None
    mip_start_used: bool | None = None
    objective_value: int | None = None

    @property
    def overrun(self) -> float:
        return max(0.0, self.elapsed - self.budget)

    @property
    def solver_overrun(self) -> float | None:
        if self.solver_elapsed is None or self.solver_limit is None:
            return None
        return max(0.0, self.solver_elapsed - self.solver_limit)


@dataclass(frozen=True)
class HybridResult:
    """Best checked plan, safe lower bound, and timing diagnostics."""

    solution: shuttle.Plan | None
    lower_bound: int
    first_feasible: float | None
    last_improvement: float | None
    stages: tuple[StageTiming, ...]
    elapsed: float
    overrun: float


@dataclass
class _Search:
    instance: dict
    started: float
    budget: float
    on_improvement: Callable[[shuttle.Plan], None] | None
    solution: shuttle.Plan | None = None
    lower_bound: int = 0
    first: float | None = None
    last: float | None = None
    stages: list[StageTiming] = field(default_factory=list)

    def record(self, stage, start, allotted, status, *, backend=None,
               solver_elapsed=None, solver_limit=None):
        start_used = None
        if backend is not None:
            solver_elapsed = backend.solver_elapsed
            solver_limit = backend.solver_limit
            start_used = getattr(backend, "start_used", None)
        objective = None if self.solution is None else self.solution["objective_value"]
        self.stages.append(StageTiming(stage, start - self.started, monotonic() - start,
                                       allotted, str(status), solver_elapsed, solver_limit,
                                       start_used, objective))

    def accept(self, plan):
        if plan is None:
            return False
        try:
            cost = shuttle.evaluate(self.instance, plan)
        except ValueError:
            return False
        if self.solution is not None and cost >= self.solution["objective_value"]:
            return False
        self.solution = plan
        self.last = monotonic() - self.started
        if self.first is None:
            self.first = self.last
        if self.on_improvement is not None:
            self.on_improvement(deepcopy(plan))
        return True

    def result(self):
        elapsed = monotonic() - self.started
        return HybridResult(self.solution, self.lower_bound, self.first, self.last,
                            tuple(self.stages), elapsed, max(0.0, elapsed - self.budget))

    def proved(self):
        return (self.solution is not None
                and self.solution["objective_value"] == self.lower_bound)


@dataclass(frozen=True)
class _Geometry:
    fleet: int
    seats: int
    first: int
    last: int
    shortest: int
    people: int
    batches: tuple
    routes: tuple
    rounds: int
    slack: int

    @property
    def near_capacity(self):
        return self.people * 5 >= 4 * self.fleet * self.rounds * self.seats


def _geometry(instance):
    batches = []
    total = defaultdict(int)
    for row in instance["arrivals"]:
        counts = {stop: n for stop, n in enumerate(row["counts"]) if n}
        if counts:
            batches.append((row["time"], counts))
            for stop, count in counts.items():
                total[stop] += count
    batches.sort(key=lambda batch: batch[0])
    if not batches or not instance["fleet_size"] or batches[-1][0] > instance["last_departure"]:
        return None
    people = sum(total.values())
    routes = []
    covered = set()
    for route_id, row in enumerate(instance["routes"]):
        positions = tuple((i, stop, ride) for i, (stop, ride) in enumerate(
            zip(row["stops"], row["ride_times"])) if stop in total)
        if positions:
            routes.append((route_id, row["duration"], positions))
            covered.update(stop for _, stop, _ in positions)
    if total.keys() - covered:
        return None
    first = batches[0][0]
    last = instance["last_departure"]
    shortest = min(duration for _, duration, _ in routes)
    fleet = min(instance["fleet_size"], people)
    seats = instance["capacity"]
    rounds, slack = divmod(last - first, shortest)
    required = (people + seats - 1) // seats
    if required > fleet * (rounds + 1):
        return None
    return _Geometry(fleet, seats, first, last, shortest, people, tuple(batches),
                     tuple(routes), rounds + 1, slack)


def _grids(data):
    """Try maximum-trip grids, including time to bank a longer route per wave."""
    # Avoid materializing dense horizons with far more slots than passengers.
    if data.rounds > min(512, data.people):
        return []
    grids = []
    max_extra = data.slack // max(1, data.rounds - 1)
    for step in dict.fromkeys((data.shortest, data.shortest + max_extra)):
        slack = data.last - data.first - (data.rounds - 1) * step
        for shift in dict.fromkeys((0, slack, slack // 2)):
            times = tuple(data.first + shift + rank * step for rank in range(data.rounds - 1))
            grid = (*times, data.last)
            if grid not in grids:
                grids.append(grid)
    return grids


def _demands(data, grid):
    demands = [defaultdict(int) for _ in grid]
    rank = 0
    for time, counts in data.batches:
        while time > grid[rank]:
            rank += 1
        for stop, n in counts.items():
            demands[rank][stop] += n
    return demands


def _load_routes(data, demand, gap, deadline):
    """Return suitable routes, discarding dominated rides on equal stop sets."""
    groups = defaultdict(list)
    people = sum(demand.values())
    minimum_load = max(1, people - (data.fleet - 1) * data.seats)
    for index, (route, duration, positions) in enumerate(data.routes):
        if index % 128 == 0 and monotonic() >= deadline:
            return [], minimum_load
        if gap is not None and duration > gap:
            continue
        usable = sorted((stop, position, ride) for position, stop, ride in positions
                        if stop in demand)
        available = sum(demand[stop] for stop, _, _ in usable)
        if available < minimum_load:
            continue
        coverage = tuple(stop for stop, _, _ in usable)
        ride = tuple(ride for _, _, ride in usable)
        previous = groups[coverage]
        if any(all(a <= b for a, b in zip(other_ride, ride))
               for _, _, _, other_ride in previous):
            continue
        previous[:] = [item for item in previous
                       if not all(a <= b for a, b in zip(ride, item[-1]))]
        previous.append((route, usable, available, ride))
    return [item[:3] for group in groups.values() for item in group], minimum_load


def _wave(search, data, highspy, demand, gap, deadline, seed):
    """Choose integer buses, leaving boarding as an integral transportation flow."""
    started = monotonic()
    budget = max(0.0, deadline - started)
    if max(data.fleet, data.seats, sum(demand.values())) > 2**53:
        return None
    routes, minimum_load = _load_routes(data, demand, gap, deadline)
    if not routes or set(demand) - {stop for _, usable, _ in routes for stop, _, _ in usable}:
        search.record("wave", started, budget, "unsupported demand")
        return None
    loads = []
    board_rows = {stop: [] for stop in sorted(demand)}
    costs = []
    upper = []
    integrality = []
    rows = []
    counts = []
    cap = data.seats
    people = sum(demand.values())
    spare = data.fleet * cap - people
    for route, usable, available in routes:
        trips = len(costs)
        counts.append(trips)
        max_trips = min(data.fleet, available // minimum_load, (available + spare) // cap)
        costs.append(0)
        upper.append(max_trips)
        integrality.append(highspy.HighsVarType.kInteger)
        positions = []
        board_columns = []
        for stop, position, ride in usable:
            col = len(costs)
            costs.append(ride if search.instance["ride_weight"] and ride <= 2**53 else 0)
            upper.append(demand[stop])
            integrality.append(highspy.HighsVarType.kContinuous)
            positions.append((position, col))
            board_columns.append(col)
            board_rows[stop].append((col, 1.0))
        rows.append((0, highspy.kHighsInf,
                     [(trips, cap), *((c, -1.0) for c in board_columns)]))
        rows.append((0, highspy.kHighsInf,
                     [(trips, -minimum_load), *((c, 1.0) for c in board_columns)]))
        if spare and max_trips > 1:
            rows.append((-spare, highspy.kHighsInf,
                         [(trips, -cap), *((c, 1.0) for c in board_columns)]))
        loads.append((route, positions))
    rows.extend((demand[stop], demand[stop], entries) for stop, entries in board_rows.items())
    rows.append(((people + cap - 1) // cap, data.fleet, [(c, 1.0) for c in counts]))
    lower_rows = []
    upper_rows = []
    offsets = [0]
    indices = []
    values = []
    for lower, bound, entries in rows:
        lower_rows.append(lower)
        upper_rows.append(bound)
        for column, value in entries:
            indices.append(column)
            values.append(value)
        offsets.append(len(indices))
    lp = highspy.HighsLp()
    lp.num_col_ = len(costs)
    lp.num_row_ = len(rows)
    lp.col_cost_ = costs
    lp.col_lower_ = [0.0] * len(costs)
    lp.col_upper_ = upper
    lp.row_lower_ = lower_rows
    lp.row_upper_ = upper_rows
    lp.integrality_ = integrality
    lp.a_matrix_.format_ = highspy.MatrixFormat.kRowwise
    lp.a_matrix_.start_ = offsets
    lp.a_matrix_.index_ = indices
    lp.a_matrix_.value_ = values
    solver = highspy.Highs()
    solver.setOptionValue("output_flag", False)
    solver.setOptionValue("threads", 1)
    solver.setOptionValue("random_seed", seed % (2**31 - 1))
    solver.setOptionValue("mip_max_improving_sols", 1)
    if solver.passModel(lp) == highspy.HighsStatus.kError:
        search.record("wave", started, budget, "model error")
        return None
    limit = 0.85 * (deadline - monotonic()) - 0.006
    if limit < 0.005:
        search.record("wave", started, budget, "build exhausted budget")
        return None
    solver.setOptionValue("time_limit", limit)
    solve_start = monotonic()
    solver.run()
    solve_elapsed = monotonic() - solve_start
    status = solver.modelStatusToString(solver.getModelStatus())
    feasible = solver.getInfo().primal_solution_status == highspy.SolutionStatus.kSolutionStatusFeasible
    search.record("wave", started, budget, (status + " (feasible)") if feasible else status,
                  solver_elapsed=solve_elapsed, solver_limit=limit)
    if not feasible:
        return None
    values = solver.getSolution().col_value
    return [(route, [(position, round(values[col])) for position, col in positions])
            for route, positions in loads if any(values[col] > 0.5 for _, col in positions)]


def _wave_plan(search, data, grid, highspy, deadline, seed):
    demands = _demands(data, grid)
    if any(sum(demand.values()) > data.fleet * data.seats for demand in demands):
        return None
    instance = search.instance
    free = []
    unused = 0
    trips = []
    cost = -instance["wait_weight"] * sum(
        time * sum(counts.values()) for time, counts in data.batches)
    for rank, (time, demand) in enumerate(zip(grid, demands)):
        if not demand:
            continue
        left = len(grid) - rank
        now = monotonic()
        limit = min(deadline, now + max(0.16, 2 * (deadline - now) / left))
        if limit - now < 0.025:
            return None
        gap = grid[rank + 1] - time if left > 1 else None
        loads = _wave(search, data, highspy, demand, gap, limit, seed)
        if loads is None:
            return None
        for route, load in loads:
            row = instance["routes"][route]
            board = [0] * len(row["stops"])
            space = data.seats
            for position, count in load:
                cost += count * (time * instance["wait_weight"]
                                 + row["ride_times"][position] * instance["ride_weight"])
                while count:
                    moved = min(space, count)
                    board[position] = moved
                    count -= moved
                    space -= moved
                    if space == 0:
                        trips.append(dict(departure=time, route=route, board=board))
                        board = [0] * len(board)
                        space = data.seats
            if space < data.seats:
                trips.append(dict(departure=time, route=route, board=board))
    for trip in trips:
        time = trip["departure"]
        if free and free[0][0] <= time:
            _, vehicle = heappop(free)
        else:
            vehicle = unused
            unused += 1
            if unused > data.fleet:
                return None
        trip["vehicle"] = vehicle
        heappush(free, (time + instance["routes"][trip["route"]]["duration"], vehicle))
    return dict(trips=trips, objective_value=cost)


def _grid_support(data, grid):
    return ((time, route) for rank, time in enumerate(grid) for route, duration, _ in data.routes
            if rank == len(grid) - 1 or time + duration <= grid[rank + 1])


def _baseline(search, allotted, seed, stage, initial=None):
    if allotted <= 0.005:
        return
    now = monotonic()
    try:
        plan = shuttle.solve(search.instance, time_limit=allotted, seed=seed, initial=initial)
    except (ImportError, RuntimeError) as error:
        search.record(stage, now, allotted, error)
        return
    improved = search.accept(plan)
    search.record(stage, now, allotted, "improved" if improved else "no improvement")


def _build(search, flow, budget, stage, **kwargs):
    if budget <= 0.02:
        return None
    now = monotonic()
    try:
        model = flow.build(search.instance, budget, **kwargs)
    except (ImportError, RuntimeError, ValueError) as error:
        search.record(stage, now, budget, error)
        return None
    search.record(stage, now, budget, "built" if model is not None else "unavailable")
    return model


def _mip(search, flow, model, allotted, seed, stage, *, initial=None, feasibility_only=False,
         presolve=False):
    if model is None or allotted <= 0.035:
        return None
    now = monotonic()
    try:
        result = flow.solve(model, allotted, initial=initial, seed=seed,
                            feasibility_only=feasibility_only, presolve=presolve,
                            on_improvement=search.accept)
    except (ImportError, RuntimeError) as error:
        search.record(stage, now, allotted, error)
        return None
    search.accept(result.solution)
    search.record(stage, now, allotted, result.status, backend=result)
    return result.solution


def solve(instance: dict, time_limit: float = 1.0, seed: int = 0, *,
          initial: shuttle.Plan | None = None, construction_only: bool = False,
          on_improvement: Callable[[shuttle.Plan], None] | None = None) -> HybridResult:
    """Run shuttle construction, a safe flow LP, MIP and rounded warm-start search.

    Pass ``construction_only=True`` to stop at the first checked plan. The reported
    bound is zero until an unrestricted flow LP provides a certified improvement.
    HiGHS is optional. If it is unavailable, use the original shuttle solver.
    Time is cooperative and includes building, solving, extracting and checking.
    If supplied, ``on_improvement`` receives a copy of each checked incumbent.
    """
    started = monotonic()
    if type(time_limit) not in (int, float) or not isfinite(time_limit) or time_limit < 0:
        raise ValueError("time_limit must be finite and nonnegative")
    if type(seed) is not int or seed < 0:
        raise ValueError("seed must be a nonnegative integer")
    deadline = started + time_limit - min(0.25, 0.09 * time_limit)
    search = _Search(instance, started, time_limit, on_improvement)
    search.accept(shuttle.solve(instance, time_limit=0, initial=initial))
    if search.proved() or (construction_only and search.solution is not None):
        return search.result()
    if monotonic() >= deadline:
        return search.result()
    data = _geometry(instance)
    if data is None:
        return search.result()
    grids = _grids(data) if data.near_capacity else []
    if deadline - monotonic() < 0.12:
        _baseline(search, 0.75 * (deadline - monotonic()), seed, "baseline", search.solution)
        return search.result()
    # Some distributions of OR-Tools and highspy load incompatible HiGHS
    # libraries. Import this solver's backend before the existing search.
    importing = monotonic()
    try:
        import highspy
        from . import shuttle_flow as flow
    except ImportError as error:
        search.record("backend import", importing, max(0.0, deadline - importing), error)
        _baseline(search, 0.75 * (deadline - monotonic()), seed, "fallback", search.solution)
        return search.result()
    if grids and search.solution is None:
        wave_deadline = min(deadline, monotonic() + min(6.0, 0.45 * time_limit))
        for grid in grids:
            if monotonic() >= wave_deadline:
                break
            if search.accept(_wave_plan(search, data, grid, highspy, wave_deadline, seed)):
                break
    if search.solution is None:
        _baseline(search, min(0.9, 0.12 * time_limit, deadline - monotonic()), seed, "baseline")
    if search.proved() or (construction_only and search.solution is not None):
        return search.result()
    if deadline - monotonic() < 0.06:
        return search.result()
    if grids and search.solution is None:
        for grid in grids[:2]:
            remaining = deadline - monotonic()
            if remaining < 0.15:
                break
            start = monotonic()
            support = _grid_support(data, grid)
            budget = max(0.0, min(0.8, 0.2 * remaining) - (monotonic() - start))
            model = _build(search, flow, budget, "restricted build", departures=support)
            _mip(search, flow, model, min(4.0, 0.25 * (deadline - monotonic())), seed,
                 "restricted feasibility", feasibility_only=True, presolve=True)
            if search.solution is not None:
                break
    if construction_only and search.solution is not None:
        return search.result()

    remaining = deadline - monotonic()
    model = _build(search, flow, min(5.0, 0.3 * remaining), "flow build", initial=search.solution)
    bound = None
    if model is not None and not construction_only and deadline - monotonic() > 0.09:
        now = monotonic()
        allotted = min(8.0, 0.30 * (deadline - now))
        try:
            bound = flow.relax(model, allotted, method="ipm")
        except (ImportError, RuntimeError) as error:
            search.record("flow LP", now, allotted, error)
        else:
            if bound.lower_bound is not None:
                search.lower_bound = max(0, bound.lower_bound)
            search.record("flow LP", now, allotted, bound.status, backend=bound)
    if model is not None and not search.proved():
        remaining = deadline - monotonic()
        mip_share = 0.95 if construction_only or search.solution is None else 0.67
        _mip(search, flow, model, mip_share * remaining, seed, "flow MIP",
             initial=search.solution, feasibility_only=construction_only)
    if construction_only and search.solution is not None:
        return search.result()
    if bound is not None and bound.values is not None and not search.proved():
        now = monotonic()
        allotted = min(1.5, 0.40 * (deadline - now))
        if allotted > 0.02:
            rounded = None
            try:
                rounded = flow.round_result(model, bound.values, allotted,
                                            on_improvement=search.accept)
            except (ImportError, RuntimeError) as error:
                search.record("LP rounding", now, allotted, error)
            else:
                search.accept(rounded.solution)
                search.record("LP rounding", now, allotted, rounded.status, backend=rounded)
            if rounded is not None and rounded.solution is not None:
                _baseline(search, min(3.0, 0.35 * (deadline - monotonic())), seed,
                          "rounded warm start", rounded.solution)
    if not search.proved():
        _baseline(search, min(7.0, 0.75 * (deadline - monotonic())), seed,
                  "shuttle warm start", search.solution)
    return search.result()
