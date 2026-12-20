"""Optional HiGHS vehicle flow for single-depot fixed-route shuttle dispatch."""

from __future__ import annotations

from bisect import bisect_right
from collections import defaultdict, deque
from copy import deepcopy
from dataclasses import dataclass
from heapq import heapify, heappop, heappush
from itertools import accumulate
from math import ceil, inf, isfinite
from time import monotonic
from typing import TYPE_CHECKING

from . import shuttle

if TYPE_CHECKING:
    from collections.abc import Callable, Iterable

    import numpy as np
    from scipy.sparse import csc_matrix


Pair = tuple[int, int]


@dataclass(frozen=True)
class FlowModel:
    """A prepared vehicle-flow model reusable for LP and MIP solves.

    Entries of `departures` are (departure minute, route index). These indices
    refer to synthetic duration classes when `grouped_routes` is true. With
    `time_step > 1` the minutes are the starts of relaxed time buckets.
    The matrix and index fields are internal and must be treated as read-only.
    """

    departures: tuple[Pair, ...]
    time_step: int
    grouped_routes: bool
    certified: bool
    build_elapsed: float
    _case: shuttle.ShuttleCase
    _route_map: dict[int, int]
    _shift_initial: bool
    _origin: int
    _times: tuple[int, ...]
    _stops: tuple[int, ...]
    _boards: tuple[tuple[Pair, ...], ...]
    _starts: tuple[int, ...]
    _matrix: csc_matrix
    _row_rhs: np.ndarray
    _col_cost: np.ndarray
    _col_upper: np.ndarray
    _offset: int
    _ride_floor: int | None

    @property
    def rows(self) -> int:
        """Number of model constraints."""
        return self._matrix.shape[0]

    @property
    def columns(self) -> int:
        """Number of model variables."""
        return self._matrix.shape[1]

    @property
    def nonzeros(self) -> int:
        """Number of nonzero matrix entries."""
        return self._matrix.nnz

    def departure_values(self, values: np.ndarray) -> np.ndarray:
        """Return the y values in the order of `departures`."""
        return values[list(self._starts)]


@dataclass(frozen=True)
class FlowBound:
    """Certified cost bound, LP values when available, and wall-clock timings."""

    lower_bound: int | None
    status: str
    values: np.ndarray | None
    elapsed: float
    solver_elapsed: float = 0.0
    solver_limit: float = 0.0
    certificate: str | None = None
    raw_objective: float | None = None

    @property
    def solver_overrun(self) -> float:
        """Wall time spent inside HiGHS beyond its assigned time limit."""
        return max(0.0, self.solver_elapsed - self.solver_limit)


@dataclass(frozen=True)
class FlowSolve:
    """Checked integer dispatch and wall-clock timings for one HiGHS run."""

    solution: shuttle.Plan | None
    status: str
    elapsed: float
    solver_elapsed: float = 0.0
    solver_limit: float = 0.0
    first_feasible_seconds: float | None = None
    last_improvement_seconds: float | None = None
    start_used: bool = False

    @property
    def solver_overrun(self) -> float:
        """Wall time spent inside HiGHS beyond its assigned time limit."""
        return max(0.0, self.solver_elapsed - self.solver_limit)


def _deadline(seconds: float) -> tuple[float, float]:
    if type(seconds) not in (float, int) or not isfinite(seconds) or seconds < 0:
        raise ValueError("seconds must be finite and nonnegative")
    start = monotonic()
    return start, start + seconds


def _route_map(case, deadline, *, dominate):
    if not dominate:
        return {route: route for route in case.active}
    weights = {r: {s: case.ride * ride for _, s, ride in active}
               for r, active in case.active.items()}
    ranking = sorted(case.active, key=lambda r: (
        case.routes[r].duration, -len(weights[r]), sum(weights[r].values()), r))
    retained = []
    route_map = {}
    for r in ranking:
        if monotonic() >= deadline:
            return None
        ride = weights[r]
        for i, candidate in enumerate(retained):
            if i % 1024 == 0 and monotonic() >= deadline:
                return None
            other = weights[candidate]
            if len(other) >= len(ride) and all(other.get(s, inf) <= c for s, c in ride.items()):
                route_map[r] = candidate
                break
        else:
            retained.append(r)
            route_map[r] = r
    return route_map


def _event_times(releases, durations, first, last, deadline, *, dense):
    if dense:
        return range(first, last + 1)
    added = set(releases)
    heap = list(added)
    heapify(heap)
    while heap:
        if monotonic() >= deadline:
            return None
        time = heappop(heap)
        for duration in durations:
            end = time + duration
            if end > last:
                break
            if end not in added:
                added.add(end)
                heappush(heap, end)
    return sorted(added)


def build(
    instance: dict,
    seconds: float = 1.0,
    *,
    reduction: str = "safe",
    time_step: int = 1,
    group_routes: bool = False,
    departures: Iterable[Pair] | None = None,
    initial: shuttle.Plan | None = None,
) -> FlowModel | None:
    """Build an exact flow, or a certified coarse LP, within a build budget.

    `reduction="safe"` drops dominated routes and closes useful release
    minutes under route returns. `reduction="none"` scans all integer minutes.
    For either setting, a route or boarding variable with no eligible
    released riders is omitted. `time_step > 1` is a lower-bound relaxation
    only. It rounds releases and departures down to buckets and shortens
    return times by rounding each duration down to a whole number of buckets.
    `group_routes=True` is also LP-only. Each duration class can visit any stop
    in the class at that stop's minimum ride time within the class.

    Explicit (minute, original route index) `departures` restrict the integer
    model to those pairs plus trips in `initial`. The restriction disables cost
    certification. `None` means the build reached its deadline.
    """
    start, deadline = _deadline(seconds)
    case = shuttle.prepare(instance)
    if group_routes:
        if departures is not None or initial is not None:
            raise ValueError("grouped routes require unrestricted LP support")
        classes = defaultdict(dict)
        for i, (r, active) in enumerate(case.active.items()):
            if i % 512 == 0 and monotonic() >= deadline:
                return None
            ride_times = classes[case.routes[r].duration]
            for _, s, ride in active:
                ride_times[s] = min(ride, ride_times.get(s, ride))
        synthetic = [dict(duration=duration, stops=tuple(rides), ride_times=tuple(rides.values()))
                     for duration, rides in sorted(classes.items())]
        case = shuttle.prepare(dict(instance, routes=synthetic))
    return _build(case, start, deadline, reduction=reduction, time_step=time_step,
                  grouped_routes=group_routes, departures=departures, initial=initial)


def _build(case, start, deadline, *, reduction="safe", time_step=1,
           grouped_routes=False, departures=None, initial=None):
    if reduction not in {"safe", "none"}:
        raise ValueError("reduction must be 'safe' or 'none'")
    if type(time_step) is not int or time_step < 1:
        raise ValueError("time_step must be a positive integer")
    if departures is not None and time_step != 1:
        raise ValueError("explicit departures require time_step=1")
    if initial is not None:
        case.evaluate(initial)
    if monotonic() >= deadline:
        return None

    import numpy as np
    from scipy.sparse import csc_matrix

    route_map = _route_map(case, deadline, dominate=reduction == "safe" and departures is None)
    if route_map is None:
        return None
    routes = sorted(set(route_map.values()))
    stops = tuple(sorted(case.total))
    stop_ids = {s: i for i, s in enumerate(stops)}
    origin = case.events[0] if stops else 0
    finish = (case.last - origin) // time_step
    releases = defaultdict(dict)
    late_releases = defaultdict(list)
    release_times = {}
    prefixes = {}
    for s, counts in case.releases.items():
        grouped = defaultdict(int)
        for t, n in counts:
            group, minute = divmod(t - origin, time_step)
            grouped[group] += n
            releases[group][s] = grouped[group]
            if minute and case.wait:
                late_releases[group, s].append((minute, n))
        release_times[s] = tuple(grouped)
        prefixes[s] = tuple(accumulate(grouped.values()))

    lengths = {r: case.routes[r].duration // time_step for r in routes}
    offered = None
    if departures is not None:
        offered = set()
        for pair in departures:
            if monotonic() >= deadline:
                return None
            try:
                t, r = pair
            except (ValueError, TypeError) as error:
                raise ValueError("each departure must contain a minute and route index") from error
            if (type(t) is not int or not 0 <= t <= case.last
                    or type(r) is not int or not 0 <= r < len(case.routes)):
                raise ValueError("departure minute or route index outside the instance")
            offered.add((t - origin, r))
        if initial is not None:
            offered.update((trip["departure"] - origin, trip["route"]) for trip in initial["trips"])

    pairs, boards, limits = [], [], []
    people = sum(case.total.values())
    fleet = min(case.fleet, people)
    if case.events and case.events[-1] <= case.last and fleet and routes:
        if offered is not None:
            candidates = sorted(offered)
        else:
            departure_times = _event_times(releases, sorted(set(lengths.values())), 0,
                                           finish, deadline, dense=reduction == "none")
            if departure_times is None:
                return None
            candidates = ((t, r) for t in departure_times for r in routes)
        shortest = min(lengths.values())
        min_trips = (people + case.capacity - 1) // case.capacity
        max_trips = finish // shortest + 1 if shortest else None
        for i, (t, r) in enumerate(candidates):
            if i % 512 == 0 and monotonic() >= deadline:
                return None
            if t < 0 or r not in lengths:
                continue
            duration = lengths[r]
            if time_step == 1 and reduction == "safe":
                before = t // shortest
                after = max(0, (finish - t - duration) // shortest + 1)
                if (fleet - 1) * max_trips + before + 1 + after < min_trips:
                    continue
            eligible = []
            for index, s, _ in case.active[r]:
                count_index = bisect_right(release_times[s], t) - 1
                if count_index >= 0:
                    eligible.append((index, s, prefixes[s][count_index]))
            if eligible:
                pairs.append((t, r))
                boards.append(tuple((index, s) for index, s, _ in eligible))
                available = sum(n for _, _, n in eligible)
                ntrips = min(fleet, available) if duration else available
                limits.append((ntrips, tuple(min(case.capacity * ntrips, n)
                                             for _, _, n in eligible)))

    time_set = set(releases)
    for i, (t, r) in enumerate(pairs):
        if i % 512 == 0 and monotonic() >= deadline:
            return None
        time_set.add(t)
        end = t + lengths[r]
        if end <= finish:
            time_set.add(end)
    times = tuple(sorted(time_set))
    time_ids = {t: i for i, t in enumerate(times)}
    ntimes = len(times)
    width = 1 + len(stops)
    offset = -(case.release_cost - case.wait * origin * people)
    rows = ntimes * width
    late_start = rows + 2 * len(pairs)
    late_rows = {key: late_start + i for i, key in enumerate(late_releases)}
    row_rhs = np.zeros(late_start + len(late_rows))
    ptr, index, val, cost, upper = [0], [], [], [], []

    def column(entries, coefficient, bound):
        for row, value in entries:
            index.append(row)
            val.append(value)
        ptr.append(len(index))
        cost.append(coefficient)
        upper.append(bound)

    waiting = dict.fromkeys(stops, 0)
    for i, t in enumerate(times):
        if i % 256 == 0 and monotonic() >= deadline:
            return None
        row = i * width
        following = row + width
        idle_entries = [(row, 1)]
        if i + 1 < ntimes:
            idle_entries.append((following, -1))
        column(idle_entries, 0, fleet)
        for j, s in enumerate(stops, 1):
            count = releases.get(t, {}).get(s, 0)
            row_rhs[row + j] = count
            waiting[s] += count
            if i + 1 < ntimes:
                entries = [(row + j, 1), (following + j, -1)]
                correction = late_rows.get((t, s))
                if correction is not None:
                    entries.append((correction, 1))
                column(entries, 0, waiting[s])
    if times:
        row_rhs[0] = fleet

    starts = []
    for i, ((t, r), (ny, nb), eligible) in enumerate(zip(pairs, limits, boards)):
        if i % 512 == 0 and monotonic() >= deadline:
            return None
        lower, upper_row = rows + 2 * i, rows + 2 * i + 1
        entries = [(lower, -1), (upper_row, -case.capacity)]
        end = t + lengths[r]
        row = time_ids[t] * width
        if end != t:
            entries.insert(0, (row, 1))
            if end in time_ids:
                entries.insert(1, (time_ids[end] * width, -1))
        starts.append(len(cost))
        column(entries, 0, ny)
        route = case.routes[r]
        for (j, s), limit in zip(eligible, nb):
            coefficient = case.wait * t * time_step + case.ride * route.ride[j]
            column(((row + stop_ids[s] + 1, 1), (lower, 1), (upper_row, 1)),
                   coefficient, limit)
    for key, releases_in_bucket in late_releases.items():
        row = late_rows[key]
        row_rhs[row] = sum(n for _, n in releases_in_bucket)
        for minute, n in releases_in_bucket:
            column(((row, 1),), case.wait * minute, n)

    if people:
        max_count = max(case.total.values())
        max_coefficient = max(cost, default=0)
        if max(max_count, case.capacity, abs(offset), max_coefficient, fleet,
               max(upper, default=0)) > 2**53:
            raise ValueError("shuttle flow requires exactly representable integer model data")
    matrix = csc_matrix((np.asarray(val, dtype=np.float64), np.asarray(index, dtype=np.int32),
                         np.asarray(ptr, dtype=np.int32)), shape=(len(row_rhs), len(cost)))
    ride_floor = None
    if case.total.keys() <= case.min_ride.keys():
        ride_floor = case.ride * sum(case.min_ride[s] * count for s, count in case.total.items())
    if monotonic() >= deadline:
        return None
    return FlowModel(tuple((origin + t * time_step, r) for t, r in pairs), time_step, grouped_routes,
                     departures is None, monotonic() - start, case, route_map,
                     reduction == "safe" and departures is None, origin, times, stops,
                     tuple(boards), tuple(starts), matrix, row_rhs,
                     np.asarray(cost, dtype=np.float64), np.asarray(upper, dtype=np.float64),
                     offset, ride_floor)


def _highs_model(model, mip, feasibility_only):
    import highspy as highs
    import numpy as np

    lp = highs.HighsLp()
    lp.num_col_ = model.columns
    lp.num_row_ = model.rows
    lp.col_lower_ = np.zeros(model.columns)
    lp.col_upper_ = model._col_upper
    if feasibility_only:
        lp.col_cost_ = np.zeros(model.columns)
    else:
        lp.col_cost_ = model._col_cost
        lp.offset_ = model._offset
    lo, hi = model._row_rhs.copy(), model._row_rhs.copy()
    nbalances = len(model._times) * (1 + len(model._stops))
    end_capacity = nbalances + 2 * len(model.departures)
    lo[nbalances + 1:end_capacity:2] = -np.inf
    hi[nbalances:end_capacity:2] = np.inf
    hi[end_capacity:] = np.inf
    lp.row_lower_, lp.row_upper_ = lo, hi
    if mip and model._starts:
        ncontinuous = model._starts[0]
        lp.integrality_ = ([highs.HighsVarType.kContinuous] * ncontinuous
                           + [highs.HighsVarType.kInteger] * (model.columns - ncontinuous))
    lp.a_matrix_.format_ = highs.MatrixFormat.kColwise
    lp.a_matrix_.num_col_ = model.columns
    lp.a_matrix_.num_row_ = model.rows
    lp.a_matrix_.start_ = model._matrix.indptr
    lp.a_matrix_.index_ = model._matrix.indices
    lp.a_matrix_.value_ = model._matrix.data
    return lp, lo, hi


def _runner(lp, method, seed, *, presolve):
    import highspy as highs

    runner = highs.Highs()
    runner.setOptionValue("output_flag", False)
    runner.setOptionValue("threads", 1)
    runner.setOptionValue("random_seed", seed % 2**31)
    runner.setOptionValue("presolve", "on" if presolve else "off")
    runner.setOptionValue("mip_rel_gap", 0.0)
    runner.setOptionValue("mip_abs_gap", 0.0)
    if method == "dual":
        runner.setOptionValue("solver", "simplex")
        runner.setOptionValue("simplex_strategy", 1)
    elif method == "ipm":
        runner.setOptionValue("solver", "ipm")
        runner.setOptionValue("run_crossover", "off")
    if runner.passModel(lp) == highs.HighsStatus.kError:
        raise RuntimeError("HiGHS rejected the shuttle flow model")
    return runner


def _run(runner, start, deadline):
    import highspy as highs

    remaining = max(0.0, deadline - monotonic())
    limit = max(0.0, remaining - min(0.35, 0.08 * (deadline - start)))
    if not limit:
        return "time_limit", 0.0, 0.0
    runner.setOptionValue("time_limit", limit)
    before = monotonic()
    status = runner.run()
    elapsed = monotonic() - before
    if status == highs.HighsStatus.kError:
        return "solver_error", elapsed, limit
    state = runner.getModelStatus()
    if state == highs.HighsModelStatus.kTimeLimit:
        return "time_limit", elapsed, limit
    return runner.modelStatusToString(state).lower().replace(" ", "_"), elapsed, limit


def _safe_bound(model, row_duals, lo, hi):
    import lp_ip_craft as lp
    import numpy as np

    # A tiny wrong-sign multiplier on an unbounded row side makes the
    # Lagrangian certificate unavailable. Zero it and recompute *all*
    # reduced-cost residuals against the original bounded model.
    row_duals = np.asarray(row_duals, dtype=float).copy()
    row_duals[np.isneginf(lo) & (row_duals > 0)] = 0.0
    row_duals[np.isposinf(hi) & (row_duals < 0)] = 0.0
    csr = model._matrix.tocsr()
    certificate = lp.safe_dual_bound(
        lp.Model(objective=model._col_cost, objective_offset=model._offset,
                 lower=np.zeros(model.columns), upper=model._col_upper,
                 row_lower=lo, row_upper=hi, indptr=csr.indptr, indices=csr.indices,
                 values=csr.data), row_duals)
    return certificate


def relax(model: FlowModel, seconds: float = 1.0, *, method: str = "auto",
          presolve: bool = False) -> FlowBound:
    """Solve the LP and certify its lower bound using LP-IP-Craft row duals.

    The certificate uses a bounded-variable Lagrangian correction. A structural
    nonnegative riding-cost bound is available even when HiGHS returns no duals.
    A restricted departure model produces LP values without a certificate.
    """
    start, deadline = _deadline(seconds)
    if method not in {"auto", "dual", "ipm"}:
        raise ValueError("method must be 'auto', 'dual', or 'ipm'")
    floor = (model._ride_floor or 0) if model.certified else None
    if not model._case.total:
        return FlowBound(floor, "optimal", None, monotonic() - start)
    if not model.departures or model._case.events[-1] > model._case.last:
        return FlowBound(floor, "infeasible", None, monotonic() - start)
    if model._case.total.keys() - model._case.min_ride.keys():
        return FlowBound(floor, "infeasible", None, monotonic() - start)
    if monotonic() >= deadline:
        return FlowBound(floor, "time_limit", None, monotonic() - start)

    import numpy as np

    lp, lo, hi = _highs_model(model, False, False)
    runner = _runner(lp, method, 0, presolve=presolve)
    status, solved, limit = _run(runner, start, deadline)
    solution = runner.getSolution()
    values = np.asarray(solution.col_value) if solution.value_valid else None
    certificate_status, raw = None, None
    if values is not None:
        raw = runner.getObjectiveValue()
    if model.certified and solution.dual_valid:
        try:
            certificate = _safe_bound(model, solution.row_dual, lo, hi)
        except ImportError:
            certificate_status = "unavailable"
        else:
            certificate_status = certificate.status
            if certificate.bound is not None:
                floor = max(floor, ceil(certificate.bound))
    return FlowBound(floor, status, values, monotonic() - start, solved, limit,
                     certificate_status, raw)


def lower_bound(
    instance: dict, seconds: float = 1.0, *, time_step: int = 1, method: str = "auto",
    group_routes: bool = False,
) -> FlowBound:
    """Build and solve a certified shuttle relaxation within one budget."""
    start, deadline = _deadline(seconds)
    model = build(instance, seconds, time_step=time_step, group_routes=group_routes)
    if model is None:
        return FlowBound(0, "build_time_limit", None, monotonic() - start)
    result = relax(model, max(0.0, deadline - monotonic()), method=method)
    return FlowBound(result.lower_bound, result.status, result.values, monotonic() - start,
                     result.solver_elapsed, result.solver_limit, result.certificate,
                     result.raw_objective)


def decode(model: FlowModel, values: np.ndarray) -> shuttle.Plan | None:
    """Convert a numerically integral flow into a checked dispatch."""
    import numpy as np

    if model.time_step != 1 or model.grouped_routes:
        raise ValueError("cannot decode a coarse or grouped flow")
    values = np.asarray(values)
    if values.shape != (model.columns,):
        return None
    case = model._case
    trips = []
    fleet = [(0, vehicle) for vehicle in range(min(case.fleet, sum(case.total.values())))]
    occupied = model.departure_values(values)
    if np.any(~np.isfinite(values)) or np.any(np.abs(occupied - np.rint(occupied)) > 1e-5):
        return None
    cost = -case.release_cost
    for i in np.flatnonzero(occupied > 0.5):
        t, r = model.departures[i]
        count = round(occupied[i])
        data = model._boards[i]
        row = model._starts[i] + 1
        placed = values[row:row + len(data)]
        if np.any(np.abs(placed - np.rint(placed)) > 1e-5) or np.any(placed < -1e-5):
            return None
        available = [round(v) for v in placed]
        remaining = sum(available)
        if not count <= remaining <= case.capacity * count:
            return None
        for j in range(count):
            if not fleet or fleet[0][0] > t:
                return None
            _, vehicle = heappop(fleet)
            heappush(fleet, (t + case.routes[r].duration, vehicle))
            capacity = min(case.capacity, remaining - (count - j - 1))
            remaining -= capacity
            board = [0] * len(case.routes[r].stops)
            for k, (position, _) in enumerate(data):
                moved = min(available[k], capacity)
                board[position] = moved
                available[k] -= moved
                capacity -= moved
                if not capacity:
                    break
            trips.append(dict(vehicle=vehicle, departure=t, route=r, board=board))
            cost += case.cost(t, board, r)
    answer = dict(trips=trips, objective_value=cost)
    try:
        case.evaluate(answer)
    except ValueError:
        return None
    return answer


def _start_vector(model, initial):
    import numpy as np

    case = model._case
    count_by_pair = defaultdict(int)
    board_by_pair = defaultdict(lambda: defaultdict(int))
    release = {s: deque(([t, q] for t, q in values)) for s, values in case.releases.items()}
    free = defaultdict(int)
    for trip in sorted(initial["trips"], key=lambda trip: (trip["departure"], trip["vehicle"])):
        source = trip["route"]
        route = model._route_map.get(source, source)
        t, vehicle = trip["departure"], trip["vehicle"]
        board = zip(case.routes[source].stops, trip["board"])
        if model._shift_initial:
            t = free[vehicle]
        for s, q in board:
            if q and model._shift_initial:
                unassigned = q
                queue = release[s]
                while unassigned:
                    ready, n = queue[0]
                    t = max(t, ready)
                    assign = min(unassigned, n)
                    unassigned -= assign
                    if assign == n:
                        queue.popleft()
                    else:
                        queue[0][1] -= assign
        free[vehicle] = t + case.routes[route].duration
        pair = t, route
        count_by_pair[pair] += 1
        for s, q in zip(case.routes[source].stops, trip["board"]):
            if q:
                board_by_pair[pair][s] += q

    values = np.zeros(model.columns)
    arrivals = defaultdict(int)
    returns = defaultdict(int)
    boardings = defaultdict(dict)
    for i, pair in enumerate(model.departures):
        count = count_by_pair.pop(pair, 0)
        if not count:
            continue
        t, r = pair
        model_t = t - model._origin
        values[model._starts[i]] = count
        arrivals[model_t] += count
        returns[model_t + case.routes[r].duration] += count
        for j, (_, s) in enumerate(model._boards[i], 1):
            boarded = board_by_pair[pair].pop(s, 0)
            values[model._starts[i] + j] = boarded
            boardings[model_t][s] = boardings[model_t].get(s, 0) + boarded
        if board_by_pair[pair]:
            return None
    if count_by_pair:
        return None
    idle = min(case.fleet, sum(case.total.values()))
    waiting = dict.fromkeys(model._stops, 0)
    width = 1 + len(model._stops)
    releases = dict(case.arrivals)
    for i, t in enumerate(model._times):
        idle += returns[t] - arrivals[t]
        values[i * width] = idle
        if i + 1 == len(model._times):
            break
        for j, s in enumerate(model._stops, 1):
            waiting[s] += releases.get(t + model._origin, {}).get(s, 0) - boardings[t].get(s, 0)
            values[i * width + j] = waiting[s]
    return values


def solve(
    model: FlowModel,
    seconds: float = 1.0,
    *,
    initial: shuttle.Plan | None = None,
    seed: int = 41,
    feasibility_only: bool = False,
    presolve: bool = False,
    on_improvement: Callable[[shuttle.Plan], None] | None = None,
) -> FlowSolve:
    """Solve the integer flow and retain the best independently replayed plan.

    A provided plan is checked before use. When possible, it is encoded as a
    complete HiGHS start, including idle vehicles and waiting riders.
    The optional callback receives each checked improvement over that plan.
    """
    start, deadline = _deadline(seconds)
    if model.time_step != 1 or model.grouped_routes:
        raise ValueError("coarse and grouped flows are available only for LP bounds")
    if type(seed) is not int or seed < 0:
        raise ValueError("seed must be a nonnegative integer")
    incumbent = None
    first = last = None
    if initial is not None:
        model._case.evaluate(initial)
        incumbent = deepcopy(initial)
        first = last = monotonic() - start

    def done(status, elapsed=0.0, limit=0.0, start_used=False):
        return FlowSolve(incumbent, status, monotonic() - start, elapsed, limit,
                         first, last, start_used)

    if not model._case.total:
        incumbent = dict(trips=[], objective_value=0)
        first = last = monotonic() - start
        return done("optimal")
    if not model.departures or model._case.total.keys() - model._case.min_ride.keys():
        return done("infeasible")
    if monotonic() >= deadline:
        return done("time_limit")

    import highspy as highs
    lp, _, _ = _highs_model(model, True, feasibility_only)
    runner = _runner(lp, "auto", seed, presolve=presolve)
    vector = _start_vector(model, initial) if initial is not None else None
    used = False
    if vector is not None:
        warm_start = highs.HighsSolution()
        warm_start.col_value = vector
        warm_start.value_valid = True
        used = runner.setSolution(warm_start) == highs.HighsStatus.kOk

    def record(values):
        nonlocal incumbent, first, last
        candidate = decode(model, values)
        if candidate is None:
            return
        if incumbent is None or candidate["objective_value"] < incumbent["objective_value"]:
            incumbent = candidate
            last = monotonic() - start
            if first is None:
                first = last
            if on_improvement is not None:
                on_improvement(deepcopy(candidate))

    def on_solution(event):
        record(event.data_out.mip_solution)

    runner.cbMipImprovingSolution.subscribe(on_solution)
    try:
        status, elapsed, limit = _run(runner, start, deadline)
    finally:
        runner.cbMipImprovingSolution.unsubscribe(on_solution)
    solution = runner.getSolution()
    if solution.value_valid:
        record(solution.col_value)
    return done(status, elapsed, limit, used)


def round_result(
    model: FlowModel, values: np.ndarray, seconds: float = 1.0, *,
    on_improvement: Callable[[shuttle.Plan], None] | None = None,
) -> FlowSolve:
    """Round a fractional departure support and report the integer solve timings."""
    start, deadline = _deadline(seconds)
    if model.time_step != 1 or model.grouped_routes:
        raise ValueError("cannot round a coarse or grouped flow")
    if monotonic() >= deadline:
        return FlowSolve(None, "time_limit", monotonic() - start)
    decoded = decode(model, values)
    if decoded is not None:
        elapsed = monotonic() - start
        if on_improvement is not None:
            on_improvement(deepcopy(decoded))
        return FlowSolve(decoded, "integral_lp", monotonic() - start, first_feasible_seconds=elapsed,
                         last_improvement_seconds=elapsed)
    selected = [pair for pair, y in zip(model.departures, model.departure_values(values))
                if y > 1e-6]
    if not selected:
        return FlowSolve(None, "empty_support", monotonic() - start)
    restricted = _build(model._case, start, deadline, departures=selected)
    if restricted is None:
        return FlowSolve(None, "build_time_limit", monotonic() - start)
    solve_start = monotonic()
    result = solve(restricted, max(0.0, deadline - solve_start), presolve=True,
                   on_improvement=on_improvement)
    prefix = solve_start - start
    first = result.first_feasible_seconds
    last = result.last_improvement_seconds
    return FlowSolve(result.solution, result.status, monotonic() - start,
                     result.solver_elapsed, result.solver_limit,
                     None if first is None else prefix + first,
                     None if last is None else prefix + last, result.start_used)


def round_solution(model: FlowModel, values: np.ndarray, seconds: float = 1.0) -> shuttle.Plan | None:
    """Return only the checked plan from `round_result`."""
    return round_result(model, values, seconds).solution
