"""Single-depot shuttle dispatch over a catalogue of timed routes."""

from __future__ import annotations

from bisect import bisect_left, bisect_right
from collections import defaultdict
from copy import deepcopy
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


class ShuttleCase:
    """Normalized instance data and replay helpers for shuttle model builders."""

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


_Case = ShuttleCase


def evaluate(instance: dict, solution: Plan) -> int:
    """Validate fleet, releases, capacity and objective, then return weighted cost."""
    return _Case(instance).evaluate(solution)


def prepare(instance: dict) -> ShuttleCase:
    """Return validated routes, release queues and cost helpers for model builders.

    Routes retain their input indices. The ``total`` and ``releases`` mappings
    cover stops with demand, and ``active`` lists the (position, stop, ride time)
    of those stops on each useful route. Treat the returned data as read-only.
    """
    return ShuttleCase(instance)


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


def _trip_windows(case, fleet, people):
    """Return forced trip spacing when every vehicle must make all possible trips."""
    shortest = min(case.routes[route].duration for route in case.active)
    span = case.last - case.events[0]
    count, slack = divmod(span, shortest)
    if (people + case.capacity - 1) // case.capacity == fleet * (count + 1):
        return shortest, count, slack
    return None


def _cp_model(deadline):
    # The first OR-Tools import takes about 0.2 s and cannot be interrupted;
    # model construction also needs time before the first deadline check.
    if deadline - monotonic() < (0.1 if "ortools.sat.python.cp_model" in sys.modules else 0.35):
        return None
    try:
        from ortools.sat.python import cp_model
    except ImportError:
        return None
    return cp_model if monotonic() < deadline else None


def _split_board(case, time, route, board, schedule):
    """Split one route's combined boardings into nonempty capacity-sized loads."""
    load = [0] * len(board)
    space = case.capacity
    for index, count in enumerate(board):
        while count:
            moved = min(space, count)
            count -= moved
            space -= moved
            load[index] = moved
            if not space:
                schedule.append((time, route, tuple(load)))
                load = [0] * len(board)
                space = case.capacity
    if space < case.capacity:
        schedule.append((time, route, tuple(load)))


def _wave_floor(case, deadline, seed):
    """Try independent synchronized departures before building a global model."""
    first = case.events[0]
    shortest = min(case.min_duration.values())
    rounds = (case.last - first) // shortest + 1
    return _wave_grid(case, deadline, seed, first, shortest, rounds)


def _shifted_wave_floor(case, deadline, seed):
    """Recover overflow between waves by trying a grid aligned to the cutoff."""
    first = case.events[0]
    shortest = min(case.min_duration.values())
    steps, slack = divmod(case.last - first, shortest)
    if not slack:
        return None
    return _wave_grid(case, deadline, seed, first + slack, shortest, steps + 1)


def _wave_grid(case, deadline, seed, first, shortest, rounds):
    """Cover one grid of waves, including riders released before its first departure."""
    people = sum(case.total.values())
    fleet = min(case.fleet, people)
    # A floor on this grid cannot fit if any wave's arrivals exceed its seats.
    # Keep the preprocessing proportional to the number of nonempty releases.
    waves = defaultdict(lambda: defaultdict(int))
    for time, counts in case.arrivals:
        rank = max(0, min(rounds - 1, (time - first + shortest - 1) // shortest))
        for stop, count in counts.items():
            waves[rank][stop] += count
    if any(sum(counts.values()) > fleet * case.capacity for counts in waves.values()):
        return None
    if max(case.capacity, fleet, people) >= 2**60:
        return None
    cp_model = _cp_model(deadline)
    if cp_model is None:
        return None

    schedule = []
    for rank, demand in sorted(waves.items()):
        time = case.last if rank == rounds - 1 else first + rank * shortest
        next_time = case.last if rank + 1 == rounds - 1 else time + shortest
        spare = fleet * case.capacity - sum(demand.values())
        trip_counts = []
        boarding = defaultdict(list)
        loads = []
        model = cp_model.CpModel()
        for index, (route_id, active) in enumerate(case.active.items()):
            if index % 128 == 0 and monotonic() >= deadline:
                return None
            route = case.routes[route_id]
            if rank < rounds - 1 and time + route.duration > next_time:
                continue
            eligible = [(i, stop, demand[stop]) for i, stop, _ in active if stop in demand]
            if not eligible:
                continue
            quantity = sum(n for _, _, n in eligible)
            max_trips = min(fleet, (quantity + min(spare, case.capacity - 1)) // case.capacity)
            if not max_trips:
                continue
            trips = model.new_int_var(0, max_trips, "")
            trip_counts.append(trips)
            board = {}
            for i, stop, count in eligible:
                board[i] = model.new_int_var(0, count, "")
                boarding[stop].append(board[i])
            load = sum(board.values())
            model.add(load <= case.capacity * trips)
            if spare < case.capacity:
                model.add(load >= case.capacity * trips - spare)
            loads.append((route_id, board))
        if demand.keys() - boarding.keys():
            return None
        for stop, count in demand.items():
            model.add(sum(boarding[stop]) == count)
        model.add(sum(trip_counts) <= fleet)
        remaining = deadline - monotonic()
        if remaining <= 0.01:
            return None
        solver = cp_model.CpSolver()
        solver.parameters.max_time_in_seconds = 0.85 * remaining
        solver.parameters.num_workers = 1
        solver.parameters.random_seed = seed % (2**31 - 1)
        if solver.solve(model) not in (cp_model.FEASIBLE, cp_model.OPTIMAL):
            return None
        for route_id, variables in loads:
            board = [0] * len(case.routes[route_id].stops)
            for i, count in variables.items():
                board[i] = solver.value(count)
            _split_board(case, time, route_id, board, schedule)
    return case.pack(schedule)


def _cp_search(case, incumbent, deadline, seed):
    cp_model = _cp_model(deadline)
    if cp_model is None:
        return incumbent

    route_positions = sum(map(len, case.active.values()))
    release_buckets = sum(map(len, case.releases.values()))
    largest_ride = max(ride for active in case.active.values() for _, _, ride in active)
    unit_cost = case.wait * case.last + case.ride * largest_ride
    people = sum(case.total.values())
    fleet = min(case.fleet, people)
    max_times = min(12_000 // len(case.active), 36_000 // route_positions)
    if (not max_times or release_buckets > 30_000
            or max(case.capacity, fleet, people, unit_cost) >= 2**60):
        return incumbent
    windows = _trip_windows(case, fleet, people)
    model = cp_model.CpModel()
    # Keep incumbent times in the reduced set. Stop at a projected size limit
    # proportional to both the number of routes and their boarding variables.
    if windows is None:
        times = _dispatch_times(case, min(deadline, monotonic() + 0.04), max_times)
    else:
        shortest, final_rank, slack = windows
        first = case.events[0]
        # Each rank lies in a disjoint window. Enumerate the whole support
        # when it fits, including late release times in the final window.
        if (final_rank + 1) * (slack + 1) <= max_times:
            times = [first + rank * shortest + offset
                     for rank in range(final_rank + 1) for offset in range(slack + 1)]
        else:
            times = _dispatch_times(case, min(deadline, monotonic() + 0.04), max_times)
            times = [time for time in times if (time - first) % shortest <= slack]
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
    # Freeing an unfinished model also takes time, so building stops with the
    # same reserve that extraction needs after a solve.
    extraction_reserve = min(0.25, 0.05 + 0.000003 * len(times) * route_positions)
    build_deadline = deadline - extraction_reserve

    release_times = {s: [time for time, _ in rows] for s, rows in case.releases.items()}
    prefix = {s: list(accumulate(count for _, count in rows)) for s, rows in case.releases.items()}
    previous_departure = None
    arrived = 0
    arrivals = iter(case.arrivals)
    arrival = next(arrivals, None)
    seats = case.capacity * fleet
    fixed_departures = windows is not None and not slack
    board_groups = defaultdict(list)
    fleet_deltas = defaultdict(list)
    rank_trips = defaultdict(list)
    objective = []
    dispatches = []
    for time in times:
        if monotonic() >= build_deadline:
            return incumbent
        if fixed_departures:
            rank = (time - first) // shortest
            # At most this many passengers could remain from earlier ranks,
            # even if all unused seats in the timetable were used up there.
            unused_seats = (final_rank + 1) * seats - people
            backlog = arrived - rank * seats + unused_seats
            while arrival is not None and arrival[0] <= time:
                arrived += sum(arrival[1].values())
                arrival = next(arrivals, None)
        eligible = {}
        for stop in case.total:
            index = bisect_right(release_times[stop], time) - 1
            if index >= 0:
                ready = prefix[stop][index]
                if fixed_departures and previous_departure is not None:
                    earlier = bisect_right(release_times[stop], previous_departure) - 1
                    if earlier >= 0:
                        ready = min(ready, ready - prefix[stop][earlier] + backlog)
                if ready > 0:
                    eligible[stop] = index, ready
        previous_departure = time
        for route_id, active in case.active.items():
            route = case.routes[route_id]
            if windows is not None:
                rank, offset = divmod(time - first, shortest)
                if rank < final_rank and offset + route.duration > shortest + slack:
                    continue
            quantity = sum(eligible[stop][1] for _, stop, _ in active if stop in eligible)
            if not quantity:
                continue
            max_trips = min(fleet, (quantity + case.capacity - 1) // case.capacity)
            trips = model.new_int_var(0, max_trips, "")
            if windows is not None:
                rank_trips[rank].append(trips)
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
                if incumbent is not None:
                    objective.append((case.wait * time + case.ride * ride) * count)
            load = sum(board.values())
            model.add(load <= case.capacity * trips)
            model.add(load >= trips)
            dispatches.append((time, route_id, board))

    if windows is not None:
        if len(rank_trips) != final_rank + 1:
            return incumbent
        for trips in rank_trips.values():
            model.add(sum(trips) == fleet)

    # Carry each stop's outstanding queue between release buckets. A bucket
    # contains all boards before the following release.
    for stop, rows in case.releases.items():
        queue = 0
        for batch, (_, count) in enumerate(rows):
            if batch % 128 == 0 and monotonic() >= build_deadline:
                return incumbent
            carry = (model.new_int_var(0, prefix[stop][batch], "")
                     if batch + 1 < len(rows) else 0)
            model.add(carry + sum(board_groups[stop, batch]) == queue + count)
            queue = carry
    # Occupancy changes only at starts and returns. Apply both at a timestamp
    # before checking capacity, so a vehicle can depart on its return time.
    occupied = 0
    for index, (_, deltas) in enumerate(sorted(fleet_deltas.items())):
        if index % 128 == 0 and monotonic() >= build_deadline:
            return incumbent
        current = model.new_int_var(0, fleet, "")
        model.add(current == occupied + sum(deltas))
        occupied = current
    if incumbent is not None:
        model.minimize(sum(objective))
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
        _split_board(case, time, route_id, board, schedule)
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


def _checked_better(case, incumbent, candidate):
    if _better(incumbent, candidate) is not incumbent:
        try:
            case.evaluate(candidate)
        except ValueError:
            return incumbent
        return candidate
    return incumbent


def _model_attempt(case, incumbent, search, *args):
    try:
        return _checked_better(case, incumbent, search(case, *args))
    except Exception:
        # A backend failure leaves the checked incumbent available and other
        # construction methods can still run.
        return incumbent


def solve(instance: dict, time_limit: float = 1.0, seed: int = 0, *,
          initial: Plan | None = None) -> Plan | None:
    """Return the best checked dispatch found, optionally improving an initial plan."""
    if type(time_limit) not in (int, float) or not isfinite(time_limit) or time_limit < 0:
        raise ValueError("time_limit must be finite and nonnegative")
    _integer(seed, "seed")
    deadline = monotonic() + time_limit
    case = _Case(instance)
    best = None
    if initial is not None:
        case.evaluate(initial)
        best = deepcopy(initial)
    people = sum(case.total.values())
    if not people:
        return dict(trips=[], objective_value=0)
    if monotonic() >= deadline:
        return best
    # A checked initial plan outranks these quick infeasibility screens.
    if not case.fleet or case.events[-1] > case.last or case.total.keys() - case.min_ride.keys():
        return best
    rounds, slack = divmod(case.last - case.events[0], min(case.min_duration.values()))
    if people > case.fleet * case.capacity * (rounds + 1):
        return best
    rng = Random(seed)
    configurations = [(0.3, 0.15, 0, 0), (0.05, 0.06, 0, 0),
                      (0.7, 0.06, 0, 0), (0.3, 0.3, 0, 0),
                      (0.2, 0.15, 0.35, 0), (0.25, 0.15, 0.7, 0)]
    configurations.extend((rng.uniform(0.05, 1), rng.uniform(0.01, 0.5),
                           rng.choice((0, 0.2, 0.5)), 0.25) for _ in range(12))
    greedy_deadline = min(deadline, monotonic() + 0.2 * time_limit)
    try:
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
            best = _checked_better(case, best, candidate)

        if people <= 12 and len(case.active) <= 24 and monotonic() < deadline:
            candidate, complete = _small_search(case, best, deadline)
            best = _checked_better(case, best, candidate)
            if complete:
                return best
    except Exception:
        if best is None:
            raise
        return best
    # Try both wave grids before the dispatch model. Each grid solves one small
    # model per wave, while the dispatch model can use most of the budget.
    for grid in (_wave_floor, _shifted_wave_floor) if slack else (_wave_floor,):
        if best is None and monotonic() < deadline:
            now = monotonic()
            stop = min(deadline, now + max(0.4 * (deadline - now), 0.4))
            best = _model_attempt(case, best, grid, stop, seed)
    if best is None and monotonic() < deadline:
        # Give the dispatch model an early attempt and leave time for
        # construction retries if it cannot provide a witness.
        now = monotonic()
        stop = min(deadline, now + max(0.6 * (deadline - now), 0.4))
        best = _model_attempt(case, best, _cp_search, best, stop, seed)
        while best is None and monotonic() < deadline:
            candidate = _greedy(case, deadline, rng.uniform(0.05, 1),
                                rng.uniform(0.01, 0.5), rng.uniform(0, 0.7),
                                rng.uniform(0.1, 0.8), rng)
            best = _checked_better(case, best, candidate)
            if best is None and monotonic() < deadline:
                candidate = _reverse(case, deadline, rng.uniform(0.35, 1.3),
                                     rng.uniform(0.3, 1), rng.uniform(0.1, 0.8), rng)
                best = _checked_better(case, best, candidate)
    if (monotonic() < deadline and
            (best is None or best["objective_value"] > case.ride * sum(
                case.min_ride[stop] * count for stop, count in case.total.items()))):
        best = _model_attempt(case, best, _cp_search, best, deadline, seed)
    return best
