"""Single-depot shuttle dispatch over a catalogue of timed routes."""

from __future__ import annotations

from bisect import bisect_left, bisect_right
from collections import defaultdict
from dataclasses import dataclass
from heapq import heapify, heappop, heappush
from itertools import accumulate
from math import isfinite
from random import Random
import sys
from time import monotonic


Plan = dict
Dispatch = tuple[int, int, tuple[int, ...]]


def _integer(value, name, minimum=0):
    if type(value) is not int or value < minimum:
        raise ValueError(f"{name} must be an integer >= {minimum}")
    return value


@dataclass(frozen=True)
class _Route:
    stops: tuple[int, ...]
    ride: tuple[int, ...]
    duration: int


class _Case:
    def __init__(self, data):
        try:
            self.fleet = _integer(data["fleet_size"], "fleet_size")
            self.capacity = _integer(data["capacity"], "capacity", 1)
            self.last = _integer(data["last_departure"], "last_departure")
            self.wait = _integer(data["wait_weight"], "wait_weight")
            self.ride = _integer(data["ride_weight"], "ride_weight")
            batches = defaultdict(lambda: defaultdict(int))
            width = None
            for arrival in data["arrivals"]:
                time = _integer(arrival["time"], "arrival time")
                counts = arrival["counts"]
                if width is not None and len(counts) != width:
                    raise ValueError("arrival count vectors must have the same length")
                width = len(counts)
                for stop, count in enumerate(counts):
                    if _integer(count, "arrival count"):
                        batches[time][stop] += count
            self.routes = []
            for route in data["routes"]:
                stops = tuple(_integer(stop, "stop") for stop in route["stops"])
                ride = tuple(_integer(time, "ride time") for time in route["ride_times"])
                duration = _integer(route["duration"], "duration", 1)
                if not stops or len(stops) != len(ride) or len(set(stops)) != len(stops):
                    raise ValueError("a route must have distinct stops and one ride time per stop")
                if width is not None and any(stop >= width for stop in stops):
                    raise ValueError("route stop is outside the arrival count vectors")
                if any(time > duration for time in ride):
                    raise ValueError("ride time cannot exceed route duration")
                self.routes.append(_Route(stops, ride, duration))
        except (KeyError, TypeError) as error:
            raise ValueError("invalid shuttle instance") from error

        self.arrivals = sorted(batches.items())
        self.events = [time for time, _ in self.arrivals]
        self.total = defaultdict(int)
        self.releases = defaultdict(list)
        self.release_cost = 0
        for time, counts in self.arrivals:
            for stop, count in counts.items():
                self.total[stop] += count
                self.releases[stop].append((time, count))
                self.release_cost += self.wait * time * count
        self.active = {}
        self.min_ride = {}
        self.min_duration = {}
        for route_id, route in enumerate(self.routes):
            active = tuple((index, stop, ride) for index, (stop, ride) in
                           enumerate(zip(route.stops, route.ride)) if stop in self.total)
            if active:
                self.active[route_id] = active
            for _, stop, ride in active:
                self.min_ride[stop] = min(self.min_ride.get(stop, ride), ride)
                self.min_duration[stop] = min(self.min_duration.get(stop, route.duration),
                                              route.duration)

    def cost(self, departure, board, route_id):
        return (self.wait * departure * sum(board)
                + self.ride * sum(count * ride for count, ride in
                                  zip(board, self.routes[route_id].ride)))

    def evaluate(self, solution):
        if not isinstance(solution, dict) or not isinstance(solution.get("trips"), list):
            raise ValueError("solution must contain a trips list")
        submitted = _integer(solution.get("objective_value"), "objective_value")
        trips = []
        for trip in solution["trips"]:
            if not isinstance(trip, dict) or set(trip) != {"vehicle", "departure", "route", "board"}:
                raise ValueError("trip must contain vehicle, departure, route and board")
            vehicle = _integer(trip["vehicle"], "vehicle")
            time = _integer(trip["departure"], "departure")
            route = _integer(trip["route"], "route")
            if vehicle >= self.fleet or time > self.last or route >= len(self.routes):
                raise ValueError("trip vehicle, departure or route is out of range")
            board = trip["board"]
            if not isinstance(board, list) or len(board) != len(self.routes[route].stops):
                raise ValueError("board must contain a count for each stop on the route")
            for count in board:
                _integer(count, "board count")
            if not 1 <= sum(board) <= self.capacity:
                raise ValueError("trip load is outside vehicle capacity")
            trips.append((time, vehicle, route, board))

        free = {}
        waiting = defaultdict(int)
        arrivals = iter(self.arrivals)
        batch = next(arrivals, None)
        cost = -self.release_cost
        remaining = sum(self.total.values())
        for time, vehicle, route_id, board in sorted(trips):
            route = self.routes[route_id]
            if free.get(vehicle, 0) > time:
                raise ValueError("vehicle is still on a previous trip")
            free[vehicle] = time + route.duration
            while batch is not None and batch[0] <= time:
                for stop, count in batch[1].items():
                    waiting[stop] += count
                batch = next(arrivals, None)
            for stop, count in zip(route.stops, board):
                if count > waiting[stop]:
                    raise ValueError(f"stop {stop} has insufficient released passengers")
                waiting[stop] -= count
                remaining -= count
            cost += self.cost(time, board, route_id)
        if remaining:
            raise ValueError("some passengers did not board by last_departure")
        if cost != submitted:
            raise ValueError(f"objective_value is {submitted}, expected {cost}")
        return cost

    def pack(self, schedule: list[Dispatch]) -> Plan:
        """Color occupied intervals with the earliest available vehicle."""
        vehicles = []
        unused = 0
        trips = []
        cost = -self.release_cost
        for time, route, board in sorted(schedule):
            if vehicles and vehicles[0][0] <= time:
                _, vehicle = heappop(vehicles)
            else:
                vehicle = unused
                unused += 1
            heappush(vehicles, (time + self.routes[route].duration, vehicle))
            trips.append(dict(departure=time, route=route, vehicle=vehicle, board=list(board)))
            cost += self.cost(time, board, route)
        return dict(trips=trips, objective_value=cost)


def evaluate(instance: dict, solution: Plan) -> int:
    """Validate fleet, releases, capacity and objective, then return weighted cost."""
    return _Case(instance).evaluate(solution)


def _greedy(case, deadline, duration_weight, ride_weight, hold, noise, rng):
    """Scan release/return events, filling each selected route from released queues."""
    arrivals = iter(case.arrivals)
    batch = next(arrivals, None)
    waiting = defaultdict(int)
    occupied = []
    fleet = min(case.fleet, sum(case.total.values()))
    schedule = []
    time = case.events[0]
    remaining = sum(case.total.values())
    while remaining and time <= case.last and monotonic() < deadline:
        while batch is not None and batch[0] <= time:
            for stop, count in batch[1].items():
                waiting[stop] += count
            batch = next(arrivals, None)
        while occupied and occupied[0] <= time:
            heappop(occupied)
        next_release = batch[0] if batch is not None else case.last + 1
        while len(occupied) < fleet:
            best = None
            best_score = float("-inf")
            for i, (route_id, active) in enumerate(case.active.items()):
                if i % 128 == 0 and monotonic() >= deadline:
                    return None
                route = case.routes[route_id]
                eligible = sorted(active, key=lambda item: (
                    -waiting[item[1]] * case.min_duration[item[1]], item[2], item[0]))
                space = case.capacity
                board = [0] * len(route.stops)
                ride_cost = 0
                for index, stop, ride in eligible:
                    count = min(space, waiting[stop])
                    board[index] = count
                    ride_cost += count * (ride - case.min_ride[stop])
                    space -= count
                    if not space:
                        break
                load = case.capacity - space
                if not load:
                    continue
                score = (load / (1 + duration_weight * route.duration)
                         - ride_weight * ride_cost / load)
                if noise:
                    score *= 1 + noise * (rng.random() - 0.5)
                if score > best_score:
                    best_score = score
                    best = route_id, tuple(board)
            if best is None:
                break
            route_id, board = best
            route = case.routes[route_id]
            load = sum(board)
            if (hold and load < case.capacity and time < next_release <= case.last
                    and next_release - time <= hold * route.duration):
                break
            for stop, count in zip(route.stops, board):
                waiting[stop] -= count
            heappush(occupied, time + route.duration)
            schedule.append((time, route_id, board))
            remaining -= load
            if not remaining:
                return case.pack(schedule)
            if monotonic() >= deadline:
                return None
        time = min(next_release, occupied[0] if occupied else case.last + 1)
    return None


def _reverse(case, deadline, duration_weight, urgency, noise, rng):
    """Reserve the latest feasible departures first, then left-shift each path."""
    remaining = dict(case.total)
    release = {s: [t for t, _ in rows] for s, rows in case.releases.items()}
    prefix = {s: [0, *accumulate(n for _, n in rows)] for s, rows in case.releases.items()}
    typical = sorted(case.routes[r].duration for r in case.active)[len(case.active) // 2]
    sentinel = case.last + max(case.routes[r].duration for r in case.active) + 1
    paths = [[] for _ in range(min(case.fleet, sum(remaining.values())))]
    slots = [(-sentinel, vehicle) for vehicle in range(len(paths))]
    people = sum(remaining.values())
    while people and monotonic() < deadline:
        negative_bound, vehicle = heappop(slots)
        bound = -negative_bound
        second = -slots[0][0] if slots else -1
        latest = {s: release[s][bisect_left(prefix[s], n) - 1]
                  for s, n in remaining.items() if n}
        forced = {}
        best_score = float("-inf")
        best = None
        for i, (route_id, active) in enumerate(case.active.items()):
            if i % 128 == 0 and monotonic() >= deadline:
                return None
            route = case.routes[route_id]
            time = case.last if bound == sentinel else bound - route.duration
            if time < case.events[0]:
                continue
            if time not in forced:
                mandatory = {}
                for stop, t in latest.items():
                    last = (case.last if second == sentinel else
                            max(second, time) - case.min_duration[stop])
                    if t > last:
                        mandatory[stop] = remaining[stop] - prefix[stop][bisect_right(release[stop], last)]
                forced[time] = mandatory, sum(mandatory.values())
            mandatory, total_forced = forced[time]
            if total_forced > case.capacity:
                continue
            candidates = []
            board = [0] * len(route.stops)
            score = 0.0
            forced_on_route = 0
            for index, stop, ride in active:
                if stop not in latest or latest[stop] > time:
                    continue
                required = mandatory.get(stop, 0)
                board[index] = required
                forced_on_route += required
                unused = remaining[stop] - required
                batch = bisect_left(prefix[stop], unused) - 1
                while unused and remaining[stop] - unused < case.capacity:
                    age = time - release[stop][batch]
                    weight = (3 * typical - urgency * age
                              - case.ride * (ride - case.min_ride[stop]) / max(1, case.wait))
                    if age < case.min_duration[stop]:
                        weight += 1.6 * typical
                    count = min(unused - prefix[stop][batch],
                                case.capacity - (remaining[stop] - unused))
                    candidates.append((weight, index, count))
                    unused -= count
                    batch -= 1
            if forced_on_route < total_forced or not (candidates or total_forced):
                continue
            space = case.capacity - total_forced
            for weight, index, count in sorted(candidates, reverse=True):
                if not space:
                    break
                count = min(space, count)
                space -= count
                board[index] += count
                score += count * weight
            score += total_forced * 3 * typical
            if bound != sentinel:
                score -= duration_weight * route.duration * case.capacity
            if noise:
                score += noise * (rng.random() - 0.5) * typical * case.capacity
            if score > best_score:
                best_score = score
                best = time, route_id, tuple(board)
        if best is None:
            return None
        time, route_id, board = best
        ready = 0
        for stop, count in zip(case.routes[route_id].stops, board):
            if count:
                ready = max(ready, latest[stop])
                remaining[stop] -= count
                people -= count
        paths[vehicle].append((ready, route_id, board))
        heappush(slots, (-time, vehicle))
    if people:
        return None
    schedule = []
    for path in paths:
        time = 0
        for ready, route, board in reversed(path):
            time = max(time, ready)
            schedule.append((time, route, board))
            time += case.routes[route].duration
    return case.pack(schedule)


def _loads(eligible, capacity, width):
    board = [0] * width

    def fill(position, space):
        if position == len(eligible) or not space:
            if space < capacity:
                yield tuple(board)
            return
        idx, quantity = eligible[position]
        for count in range(min(space, quantity), -1, -1):
            board[idx] = count
            yield from fill(position + 1, space - count)
        board[idx] = 0

    yield from fill(0, capacity)


def _small_search(case, best, deadline):
    """Branch on boarding at the next release or vehicle-return event."""
    stops = tuple(case.total)
    positions = {stop: index for index, stop in enumerate(stops)}
    totals = tuple(case.total[stop] for stop in stops)
    releases = [tuple(time for time, _ in case.releases[stop]) for stop in stops]
    prefix = [tuple(accumulate((count for _, count in case.releases[stop]), initial=0))
              for stop in stops]
    fleet = min(case.fleet, sum(totals))
    earliest_ride = tuple(case.min_ride[stop] for stop in stops)
    upper = best["objective_value"] + case.release_cost if best is not None else float("inf")
    seen = {}
    path = []
    answer = best

    def search(time, returns, remaining, cost):
        nonlocal upper, answer
        if cost >= upper:
            return
        if not any(remaining):
            upper = cost
            answer = case.pack(path)
            return
        if monotonic() >= deadline:
            raise TimeoutError
        if time > case.last:
            return
        ready = tuple(prefix[i][bisect_right(releases[i], time)]
                      for i in range(len(stops)))
        bound = cost + sum(quantity * (case.wait * time + case.ride * ride)
                           + case.wait * sum(max(0, release - time) * count
                                             for release, count in case.releases[stop])
                           for quantity, ride, stop in zip(remaining, earliest_ride, stops))
        if bound >= upper:
            return
        returns = tuple(end for end in returns if end > time)
        key = time, returns, remaining
        if cost >= seen.get(key, float("inf")):
            return
        seen[key] = cost
        if len(returns) < fleet:
            waiting = tuple(ready[i] - totals[i] + remaining[i] for i in range(len(stops)))
            for route_id, active in case.active.items():
                route = case.routes[route_id]
                eligible = [(idx, waiting[positions[stop]]) for idx, stop, _ in active
                            if waiting[positions[stop]]]
                for board in _loads(eligible, case.capacity, len(route.stops)):
                    remainder = list(remaining)
                    for idx, stop, _ in active:
                        remainder[positions[stop]] -= board[idx]
                    path.append((time, route_id, board))
                    search(time, tuple(sorted((*returns, time + route.duration))),
                           tuple(remainder), cost + case.cost(time, board, route_id))
                    path.pop()
        index = bisect_right(case.events, time)
        next_release = case.events[index] if index < len(case.events) else case.last + 1
        next_return = returns[0] if returns else case.last + 1
        search(min(next_release, next_return), returns, remaining, cost)

    try:
        search(case.events[0], (), totals, 0)
    except TimeoutError:
        return answer, False
    return answer, True


def _dispatch_times(case, deadline, limit):
    times = set(case.events)
    durations = sorted({case.routes[route].duration for route in case.active})
    pending = list(case.events)
    heapify(pending)
    while pending and len(times) < limit and monotonic() < deadline:
        time = heappop(pending)
        for duration in durations:
            end = time + duration
            if end > case.last:
                break
            if end not in times:
                times.add(end)
                heappush(pending, end)
                if len(times) >= limit:
                    break
    return sorted(times)


def _cp_search(case, incumbent, deadline, seed):
    # The first OR-Tools import takes about 0.2 s and cannot be interrupted;
    # model construction also needs time before the first deadline check.
    if deadline - monotonic() < (0.1 if "ortools.sat.python.cp_model" in sys.modules else 0.35):
        return incumbent
    try:
        from ortools.sat.python import cp_model
    except ImportError:
        return incumbent
    if monotonic() >= deadline:
        return incumbent

    route_positions = sum(map(len, case.active.values()))
    release_buckets = sum(map(len, case.releases.values()))
    largest_ride = max(ride for active in case.active.values() for _, _, ride in active)
    unit_cost = case.wait * case.last + case.ride * largest_ride
    fleet = min(case.fleet, sum(case.total.values()))
    max_times = min(12_000 // len(case.active), 36_000 // route_positions)
    if (not max_times or release_buckets > 30_000
            or max(case.capacity, fleet, sum(case.total.values()), unit_cost) >= 2**60):
        return incumbent
    model = cp_model.CpModel()
    # Keep incumbent times in the reduced set. Stop at a projected size limit
    # proportional to both the number of routes and their boarding variables.
    times = _dispatch_times(case, min(deadline, monotonic() + 0.04), max_times)
    hints = {}
    if incumbent is not None:
        for trip in incumbent["trips"]:
            key = trip["departure"], trip["route"]
            trips, board = hints.setdefault(key, (0, [0] * len(trip["board"])))
            for i, count in enumerate(trip["board"]):
                board[i] += count
            hints[key] = trips + 1, board
    required = {time for time, _ in hints}
    if len(required) > max_times:
        return incumbent
    extras = [time for time in times if time not in required]
    room = min(len(extras), max_times - len(required))
    times = sorted(required.union(extras[i * len(extras) // room] for i in range(room)))

    release_times = {s: [time for time, _ in rows] for s, rows in case.releases.items()}
    prefix = {s: list(accumulate(count for _, count in rows)) for s, rows in case.releases.items()}
    board_groups = defaultdict(list)
    fleet_deltas = defaultdict(list)
    objective = []
    dispatches = []
    for time in times:
        if monotonic() >= deadline:
            return incumbent
        eligible = {}
        for stop in case.total:
            batch = bisect_right(release_times[stop], time) - 1
            if batch >= 0:
                eligible[stop] = batch, prefix[stop][batch]
        for route_id, active in case.active.items():
            route = case.routes[route_id]
            quantity = sum(eligible[stop][1] for _, stop, _ in active if stop in eligible)
            if not quantity:
                continue
            max_trips = min(fleet, (quantity + case.capacity - 1) // case.capacity)
            trips = model.new_int_var(0, max_trips, "")
            hint = hints.get((time, route_id))
            if incumbent is not None:
                model.add_hint(trips, hint[0] if hint else 0)
            fleet_deltas[time].append(trips)
            fleet_deltas[time + route.duration].append(-trips)
            board = {}
            for index, stop, ride in active:
                if stop not in eligible:
                    continue
                batch, ready = eligible[stop]
                count = model.new_int_var(0, min(ready, max_trips * case.capacity), "")
                if incumbent is not None:
                    model.add_hint(count, hint[1][index] if hint else 0)
                board[index] = count
                board_groups[stop, batch].append(count)
                # The release accounting is a constant across complete plans.
                objective.append((case.wait * time + case.ride * ride) * count)
            load = sum(board.values())
            model.add(load <= case.capacity * trips)
            model.add(load >= trips)
            dispatches.append((time, route_id, board))

    # Carry each stop's outstanding queue between release buckets. A bucket
    # contains all boards before the following release.
    for stop, rows in case.releases.items():
        queue = 0
        for batch, (_, count) in enumerate(rows):
            if batch % 128 == 0 and monotonic() >= deadline:
                return incumbent
            carry = (model.new_int_var(0, prefix[stop][batch], "")
                     if batch + 1 < len(rows) else 0)
            model.add(carry + sum(board_groups[stop, batch]) == queue + count)
            queue = carry
    # Occupancy changes only at starts and returns. Apply both at a timestamp
    # before checking capacity, so a vehicle can depart on its return time.
    occupied = 0
    for index, (_, deltas) in enumerate(sorted(fleet_deltas.items())):
        if index % 128 == 0 and monotonic() >= deadline:
            return incumbent
        current = model.new_int_var(0, fleet, "")
        model.add(current == occupied + sum(deltas))
        occupied = current
    model.minimize(sum(objective))
    extraction_reserve = min(0.25, 0.05 + 0.000003 * len(times) * route_positions)
    remaining = deadline - monotonic() - extraction_reserve
    if remaining <= 0:
        return incumbent
    solver = cp_model.CpSolver()
    # CP-SAT can overrun its own limit by tens of milliseconds.
    solver.parameters.max_time_in_seconds = 0.9 * remaining
    solver.parameters.num_workers = 1
    solver.parameters.random_seed = seed % (2**31 - 1)
    if solver.solve(model) not in (cp_model.OPTIMAL, cp_model.FEASIBLE):
        return incumbent
    schedule = []
    for time, route_id, variables in dispatches:
        board = [0] * len(case.routes[route_id].stops)
        for index, count in variables.items():
            board[index] = solver.value(count)
        # Split a route/time group into successive capacity-sized loads.
        load = [0] * len(board)
        space = case.capacity
        for index, count in enumerate(board):
            while count:
                moved = min(space, count)
                count -= moved
                space -= moved
                load[index] = moved
                if not space:
                    schedule.append((time, route_id, tuple(load)))
                    load = [0] * len(board)
                    space = case.capacity
        if space < case.capacity:
            schedule.append((time, route_id, tuple(load)))
    candidate = case.pack(schedule)
    try:
        case.evaluate(candidate)
    except ValueError:  # never trade a checked incumbent for an unchecked model answer
        return incumbent
    return _better(incumbent, candidate)


def _better(incumbent, candidate):
    if candidate is not None and (incumbent is None
                                  or candidate["objective_value"] < incumbent["objective_value"]):
        return candidate
    return incumbent


def solve(instance: dict, time_limit: float = 1.0, seed: int = 0) -> Plan | None:
    """Return the best checked dispatch found within a cooperative time limit."""
    if type(time_limit) not in (int, float) or not isfinite(time_limit) or time_limit < 0:
        raise ValueError("time_limit must be finite and nonnegative")
    _integer(seed, "seed")
    deadline = monotonic() + time_limit
    case = _Case(instance)
    people = sum(case.total.values())
    if not people:
        return dict(trips=[], objective_value=0)
    if not case.fleet or case.events[-1] > case.last or case.total.keys() - case.min_ride.keys():
        return None
    rng = Random(seed)
    best = None
    configurations = [(0.3, 0.15, 0, 0), (0.05, 0.06, 0, 0),
                      (0.7, 0.06, 0, 0), (0.3, 0.3, 0, 0),
                      (0.2, 0.15, 0.35, 0), (0.25, 0.15, 0.7, 0)]
    configurations.extend((rng.uniform(0.05, 1), rng.uniform(0.01, 0.5),
                           rng.choice((0, 0.2, 0.5)), 0.25) for _ in range(12))
    greedy_deadline = min(deadline, monotonic() + 0.2 * time_limit)
    for i, weights in enumerate(configurations):
        # Without a witness, construction may use the whole budget.
        stop = greedy_deadline if best is not None else deadline
        if monotonic() >= stop:
            break
        if i % 2:
            duration, _, urgency, noise = weights
            candidate = _reverse(case, stop, duration + 0.3, urgency + 0.3, noise, rng)
        else:
            candidate = _greedy(case, stop, *weights, rng)
        best = _better(best, candidate)

    if people <= 12 and len(case.active) <= 24:
        best, complete = _small_search(case, best, deadline)
        if complete:
            if best is not None:
                case.evaluate(best)
            return best
    if (monotonic() < deadline and
            (best is None or best["objective_value"] > case.ride * sum(
                case.min_ride[stop] * count for stop, count in case.total.items()))):
        best = _cp_search(case, best, deadline, seed)
    if best is not None:
        case.evaluate(best)
    return best
