"""Generated timetable and crew recovery controls."""

from itertools import combinations, pairwise
from random import Random

from scheduling_craft import roster, transit


def bus_case(seed):
    rng = Random(seed)
    last = 2 * rng.randint(14, 20)
    ideal = [rng.choice([8, 10, 12]) for _ in range(2)]
    trips = [
        dict(line=line, origin=line, destination=1 - line, depart=t,
             arrive=t + rng.choice([6, 7, 8]), stop=t + 3,
             initial=t <= 4, terminal=t >= last - 4,
             ideal=ideal[line], min_gap=6, max_gap=14,
             min_dwell=2, max_dwell=5, depot_dwell=1,
             pull_in=rng.randint(2, 4), pull_out=rng.randint(2, 4))
        for line in range(2) for t in range(0, last + 1, 2)
    ]
    return transit.BusTimetable(trips, 2, rng.randint(40, 120), rng.randint(1, 3))


def vehicle_link(a, b):
    idle = b["depart"] - a["arrive"]
    if a["destination"] == b["origin"]:
        return idle - a["min_dwell"] if a["min_dwell"] <= idle <= a["max_dwell"] else None
    drive = a["pull_in"] + b["pull_out"]
    return drive if idle >= drive + a["depot_dwell"] else None


def bus_cost(p, solution):
    trips = p.trips
    chosen = [i for route in solution["routes"] for i in route]
    assert len(set(chosen)) == len(chosen)
    fleet = 0
    for route in solution["routes"]:
        fleet += p.vehicle_cost + trips[route[0]]["pull_out"] + trips[route[-1]]["pull_in"]
        for a, b in pairwise(route):
            cost = vehicle_link(trips[a], trips[b])
            assert cost is not None
            fleet += cost
    penalty = 0
    for line in range(p.lines):
        row = sorted((trips[i] for i in chosen if trips[i]["line"] == line), key=lambda t: t["stop"])
        assert row[0]["initial"] and row[-1]["terminal"]
        for a, b in pairwise(row):
            gap = b["stop"] - a["stop"]
            assert a["min_gap"] <= gap <= a["max_gap"]
            penalty += (gap - a["ideal"]) ** 2
    return penalty + p.weight * fleet


def bus_cp(p, cp):
    m = cp.CpModel()
    trips = p.trips
    ids = range(len(trips))
    used = [m.new_bool_var(f"trip_{i}") for i in ids]
    terms = []
    vehicle_arcs = {}
    for kind in ("line", "vehicle"):
        ins = [[] for _ in ids]
        outs = [[] for _ in ids]
        for i, a in enumerate(trips):
            for j, b in enumerate(trips):
                if kind == "vehicle":
                    cost = vehicle_link(a, b)
                    if cost is not None:
                        cost *= p.weight
                else:
                    gap = b["stop"] - a["stop"]
                    if a["line"] != b["line"] or not a["min_gap"] <= gap <= a["max_gap"]:
                        continue
                    cost = (gap - a["ideal"]) ** 2
                if cost is None:
                    continue
                var = m.new_bool_var(f"{kind}_{i}_{j}")
                ins[j].append(var)
                outs[i].append(var)
                terms.append(cost * var)
                if kind == "vehicle":
                    vehicle_arcs[i, j] = var
        starts, ends = {}, {}
        for i, a in enumerate(trips):
            if kind == "vehicle" or a["initial"]:
                starts[i] = m.new_bool_var(f"{kind}_start_{i}")
                ins[i].append(starts[i])
            if kind == "vehicle" or a["terminal"]:
                ends[i] = m.new_bool_var(f"{kind}_end_{i}")
                outs[i].append(ends[i])
            m.add(sum(ins[i]) == used[i])
            m.add(sum(outs[i]) == used[i])
        if kind == "line":
            for line in range(p.lines):
                m.add_exactly_one(var for i, var in starts.items() if trips[i]["line"] == line)
                m.add_exactly_one(var for i, var in ends.items() if trips[i]["line"] == line)
        else:
            terms.extend(p.weight * (p.vehicle_cost + trips[i]["pull_out"]) * v
                         for i, v in starts.items())
            terms.extend(p.weight * trips[i]["pull_in"] * v for i, v in ends.items())
    m.minimize(sum(terms))

    def decode(solver):
        successor = {i: j for (i, j), var in vehicle_arcs.items() if solver.value(var)}
        routes = []
        for i, var in starts.items():
            if not solver.value(var):
                continue
            route = [i]
            while route[-1] in successor:
                route.append(successor[route[-1]])
            routes.append(route)
        return {"routes": routes}

    return m, decode, 1


def rail_case(seed):
    rng = Random(seed)
    return transit.RailTimetable([rng.randint(1, 5), rng.randint(6, 9), rng.randint(2, 8)],
                                  4, rng.randint(4, 5), rng.randint(11, 19), 1, 5)


def rail_cost(p, solution):
    times = [0, *solution["departures"], p.period * len(p.rates)]
    assert len(times) == p.services + 2 and 0 <= times[1] <= times[-2] < times[-1]
    assert all(p.min_gap - 1e-9 <= b - a <= p.max_gap + 1e-9 for a, b in pairwise(times[1:-1]))
    waiting = score = 0
    for a, b in pairwise(times):
        arrivals = sum(r * max(0, min(b, (k + 1) * p.period) - max(a, k * p.period))
                       for k, r in enumerate(p.rates))
        score += (b - a) * (waiting + arrivals / 2)
        waiting = max(0, waiting + arrivals - p.capacity)
    return score


def rail_cp(p, cp):
    # Quarter-minute grid: the native problem also permits continuous times.
    grid = 4
    horizon = p.period * len(p.rates) * grid
    accumulated = [0]
    for t in range(horizon):
        accumulated.append(accumulated[-1] + p.rates[t // (p.period * grid)])
    total = accumulated[-1]
    m = cp.CpModel()
    departures = [m.new_int_var(0, horizon - 1, f"departure_{i}") for i in range(p.services)]
    arrivals = [m.new_int_var(0, total, f"prefix_{i}") for i in range(p.services)]
    for t, a in zip(departures, arrivals):
        m.add_element(t, accumulated, a)
    for a, b in pairwise(departures):
        m.add_linear_constraint(b - a, p.min_gap * grid, p.max_gap * grid)
    waiting = 0
    terms = []
    for i, ((a, b), (a_count, b_count)) in enumerate(zip(
        pairwise([0, *departures, horizon]), pairwise([0, *arrivals, total]),
    )):
        gap = m.new_int_var(0, horizon, f"gap_{i}")
        m.add(gap == b - a)
        area_height = m.new_int_var(0, 2 * total, f"area_height_{i}")
        m.add(area_height == 2 * waiting + b_count - a_count)
        area = m.new_int_var(0, 2 * total * horizon, f"area_{i}")
        m.add_multiplication_equality(area, [gap, area_height])
        terms.append(area)
        if i < p.services:
            after = m.new_int_var(0, total, f"queue_{i}")
            m.add_max_equality(after, [0, waiting + b_count - a_count - p.capacity * grid])
            waiting = after
    m.minimize(sum(terms))
    return m, lambda s: {"departures": [s.value(t) / grid for t in departures]}, 2 * grid ** 2


def recovery_case(seed):
    rng = Random(seed)
    n = rng.randint(6, 9)
    tasks = []
    for i in range(n):
        departure = 420 + 9 * i + rng.randint(0, 3)
        source = rng.randrange(2)
        tasks.append(dict(departure_station=source, arrival_station=1 - source,
                          departure=departure, arrival=departure + rng.randint(7, 17),
                          required_license=rng.randrange(2), cancellation_cost=rng.randint(20, 100)))
    duties = [dict(base=i % 2, current_station=i % 2, ready=410 + rng.randint(0, 6),
                   latest_end=490 + rng.randint(8, 28), known_stations=[0, 1],
                   licenses=[i, 1 - i] if i < 2 else [0],
                   allow_relief_release=(i == 2), original_tasks=[i])
              for i in range(3)]
    taxis = [{"from": a, "to": 1 - a, "minutes": rng.randint(6, 15)} for a in range(2)]
    return roster.CrewRecovery(2, tasks, duties, taxis, 4, rng.randint(10, 30), 8, 4, 16)


def recovery_completion(p, duty, route):
    taxis = {(x["from"], x["to"]): x["minutes"] for x in p.taxis}
    station, at = duty["current_station"], duty["ready"]
    via_taxi = relief = False
    for pos, j in enumerate(route):
        t = p.tasks[j]
        origin, dest = t["departure_station"], t["arrival_station"]
        if not {origin, dest} <= set(duty["known_stations"]) or (
                t["required_license"] is not None and t["required_license"] not in duty["licenses"]):
            return None
        if station != origin:
            at += taxis.get((station, origin), float("inf"))
            via_taxi = True
        elif pos:
            at += p.minimum_connection
        if at > t["departure"] or t["arrival"] > duty["latest_end"]:
            return None
        station, at = dest, t["arrival"]
    if station != duty["base"]:
        return_at = at + taxis.get((station, duty["base"]), float("inf"))
        if return_at <= duty["latest_end"]:
            station, at = duty["base"], return_at
            via_taxi = True
        elif duty.get("allow_relief_release"):
            relief = True
        else:
            return None
    return dict(tasks=list(route), uses_taxi=via_taxi, relief_release=relief,
                return_station=station, return_time=at)


def recovery_route_cost(p, duty, completion):
    route = completion["tasks"]
    original = duty["original_tasks"]
    if route == original and not completion["uses_taxi"] and not completion["relief_release"]:
        return 0
    added = len(set(route) - set(original))
    connections = len(set(pairwise(route)) - set(pairwise(original)))
    return (p.duty_change_cost + added * p.reassignment_cost + connections * p.new_transfer_cost
            + completion["uses_taxi"] * p.taxi_cost)


def recovery_cost(p, solution):
    covered = set()
    total = 0
    for duty, completion in zip(p.duties, solution["completions"], strict=True):
        assert completion == recovery_completion(p, duty, completion["tasks"])
        covered.update(completion["tasks"])
        total += recovery_route_cost(p, duty, completion)
    return total + sum(t["cancellation_cost"] for j, t in enumerate(p.tasks) if j not in covered)


def recovery_cp(p, cp):
    m = cp.CpModel()
    chronological = sorted(range(len(p.tasks)), key=lambda j: p.tasks[j]["departure"])
    columns = []
    terms = []
    covering = [[] for _ in p.tasks]
    for i, duty in enumerate(p.duties):
        options = []
        for k in range(len(chronological) + 1):
            for route in combinations(chronological, k):
                completion = recovery_completion(p, duty, route)
                if completion is None:
                    continue
                var = m.new_bool_var(f"duty_{i}_{len(options)}")
                options.append((var, completion))
                terms.append(recovery_route_cost(p, duty, completion) * var)
                for j in route:
                    covering[j].append(var)
        m.add_exactly_one(var for var, _ in options)
        columns.append(options)
    for j, choices in enumerate(covering):
        cancelled = m.new_bool_var(f"cancel_{j}")
        m.add(sum(choices) == 0).only_enforce_if(cancelled)
        m.add(sum(choices) >= 1).only_enforce_if(cancelled.Not())
        terms.append(p.tasks[j]["cancellation_cost"] * cancelled)
    m.minimize(sum(terms))
    return m, lambda s: {"completions": [next(c for v, c in row if s.value(v)) for row in columns]}, 1


MODELS = {
    "bus_timetable": (bus_case, bus_cp, bus_cost),
    "rail_timetable": (rail_case, rail_cp, rail_cost, "cp_sat", "quarter-minute grid"),
    "crew_recovery": (recovery_case, recovery_cp, recovery_cost),
}


def vehicle_crew_case(seed):
    rng = Random(seed)
    trips = []
    for i in range(rng.randint(6, 9)):
        origin = i % 2 + 1
        start = 60 + 16 * i + rng.randint(0, 4)
        trips.append(dict(start=start, end=start + rng.randint(9, 13),
                          origin=origin, destination=3 - origin))
    return transit.VehicleCrew(trips, [0, 3], [[0, 6, 8, 11], [6, 0, 4, 8],
                                              [8, 4, 0, 5], [11, 8, 5, 0]],
                               [dict(piece_count=1, piece_min=18, piece_max=75),
                                dict(piece_count=2, piece_min=18, piece_max=75, break_min=14,
                                     duty_max=138, work_max=104)], 4, 3, True)


def connection(p, depot, i, j):
    a, b = p.trips[i], p.trips[j]
    drive = p.travel_times
    gap = b["start"] - a["end"]
    if gap < drive[a["destination"]][b["origin"]]:
        return None
    home = p.depots[depot]
    return gap >= drive[a["destination"]][home] + drive[home][b["origin"]]


def piece_span(p, depot, ids):
    a, b = p.trips[ids[0]], p.trips[ids[-1]]
    home = p.depots[depot]
    return (a["start"] - p.travel_times[home][a["origin"]],
            b["end"] + p.travel_times[b["destination"]][home])


def duty_legal(p, duty, spans):
    if len(spans) != duty["piece_count"]:
        return False
    durations = [b - a for a, b in spans]
    start, end = spans[0][0] - p.sign_on, spans[-1][1] + p.sign_off
    return (
        all(duty["piece_min"] <= length <= duty["piece_max"] for length in durations)
        and all(b[0] - a[1] >= duty.get("break_min", 0) for a, b in pairwise(spans))
        and sum(durations) + p.sign_on + p.sign_off <= duty.get("work_max", float("inf"))
        and end - start <= duty.get("duty_max", float("inf"))
        and duty.get("start_min", -float("inf")) <= start <= duty.get("start_max", float("inf"))
        and end <= duty.get("end_max", float("inf"))
    )


def vehicle_crew_cost(p, solution):
    assert p.changeovers
    assert sorted(j for route in solution["routes"] for j in route["trips"]) == list(range(len(p.trips)))
    pieces = set()
    for route in solution["routes"]:
        depot, trips = route["depot"], route["trips"]
        assert depot == route["return_depot"]
        start = 0
        for k, (i, j) in enumerate(pairwise(trips), 1):
            connection_kind = connection(p, depot, i, j)
            assert connection_kind is not None
            if connection_kind:
                pieces.add((depot, tuple(trips[start:k])))
                start = k
        pieces.add((depot, tuple(trips[start:])))
    for duty in solution["duties"]:
        depot = duty["depot"]
        spans = []
        for part in duty["pieces"]:
            pieces.remove((depot, tuple(part)))
            spans.append(piece_span(p, depot, part))
        assert duty_legal(p, p.duty_types[duty["duty_type"]], spans)
    assert not pieces
    return len(solution["routes"]) + len(solution["duties"])


def vehicle_crew_cp(p, cp):
    assert p.changeovers
    m = cp.CpModel()
    trips = range(len(p.trips))
    cover = [[] for _ in trips]
    parts, chosen, starts, links, duties = [], {}, {}, {}, {}
    for depot in range(len(p.depots)):
        for n in range(1, len(trips) + 1):
            for seq in combinations(trips, n):
                if all(connection(p, depot, a, b) is False for a, b in pairwise(seq)):
                    parts.append((depot, seq))
    for i, (depot, seq) in enumerate(parts):
        chosen[i] = m.new_bool_var(f"part_{i}")
        for j in seq:
            cover[j].append(chosen[i])
    for choices in cover:
        m.add_exactly_one(choices)
    in_arcs = {i: [] for i in chosen}
    out_arcs = {i: [] for i in chosen}
    covered_by_duty = {i: [] for i in chosen}
    for i, (depot, seq) in enumerate(parts):
        span = piece_span(p, depot, seq)
        starts[i] = m.new_bool_var(f"start_{i}")
        for j, (other, seq_other) in enumerate(parts):
            if other == depot and connection(p, depot, seq[-1], seq_other[0]) is True:
                var = m.new_bool_var(f"vehicle_arc_{i}_{j}")
                links[i, j] = var
                in_arcs[j].append(var)
                out_arcs[i].append(var)
        for k, duty in enumerate(p.duty_types):
            if duty["piece_count"] == 1:
                candidates = [((i,), [span])]
            else:
                candidates = [((i, j), [span, piece_span(p, depot, seq_other)])
                              for j, (other, seq_other) in enumerate(parts)
                              if other == depot and p.trips[seq[-1]]["end"] <= p.trips[seq_other[0]]["start"]]
            for ids, spans in candidates:
                if not duty_legal(p, duty, spans):
                    continue
                variable = m.new_bool_var(f"duty_{k}_{len(duties)}")
                duties[k, ids] = variable
                for j in ids:
                    covered_by_duty[j].append(variable)
    for i in chosen:
        m.add(starts[i] + sum(in_arcs[i]) == chosen[i])
        m.add(sum(out_arcs[i]) <= chosen[i])
        m.add(sum(covered_by_duty[i]) == chosen[i])
    m.minimize(sum(starts.values()) + sum(duties.values()))

    def decode(solver):
        successor = {i: j for (i, j), var in links.items() if solver.value(var)}
        routes = []
        for i, var in starts.items():
            if not solver.value(var):
                continue
            depot, seq = parts[i]
            chain = list(seq)
            while i in successor:
                i = successor[i]
                chain.extend(parts[i][1])
            routes.append(dict(depot=depot, return_depot=depot, trips=chain))
        crew = [dict(depot=parts[ids[0]][0], duty_type=k, pieces=[list(parts[i][1]) for i in ids])
                for (k, ids), v in duties.items() if solver.value(v)]
        return dict(routes=routes, duties=crew)

    return m, decode, 1


MODELS["vehicle_crew"] = (vehicle_crew_case, vehicle_crew_cp, vehicle_crew_cost)


def depot_case(seed):
    rng = Random(seed)
    n = rng.randint(8, 13)
    trips = [dict(start=8 * j + rng.randint(0, 4)) for j in range(n)]
    for trip in trips:
        trip["end"] = trip["start"] + rng.randint(9, 19)
    depots = [dict(capacity=rng.randint(2, 4),
                   pull_out=[rng.randint(5, 14) for _ in trips],
                   pull_in=[rng.choice([None, *range(5, 15)]) for _ in trips])
              for _ in range(3)]
    connections = [{"from": i, "to": j, "cost": rng.randint(1, 9)}
                   for i, a in enumerate(trips) for j, b in enumerate(trips) if a["end"] <= b["start"]]
    return transit.DepotRoutes(trips, depots, connections)


def depot_cost(p, solution):
    nodes = [j for row in solution["routes"] for j in row["trips"]]
    assert sorted(nodes) == list(range(len(p.trips)))
    cost = 0
    counts = [0] * len(p.depots)
    arcs = {(a["from"], a["to"]): a["cost"] for a in p.connections}
    for route in solution["routes"]:
        depot, sequence = route["depot"], route["trips"]
        assert route["return_depot"] == depot
        counts[depot] += 1
        cost += p.depots[depot]["pull_out"][sequence[0]]
        cost += p.depots[depot]["pull_in"][sequence[-1]]
        cost += sum(arcs[i, j] for i, j in pairwise(sequence))
    assert all(a <= b["capacity"] for a, b in zip(counts, p.depots))
    return cost


def depot_cp(p, cp):
    m = cp.CpModel()
    trips = range(len(p.trips))
    cover = [[] for _ in trips]
    variables, terms = [], []
    for k, depot in enumerate(p.depots):
        incoming, outgoing = ([[] for _ in trips] for _ in range(2))
        starts, arcs = {}, {}
        for i in trips:
            if depot["pull_out"][i] is not None:
                var = m.new_bool_var(f"pull_out_{k}_{i}")
                starts[i] = var
                incoming[i].append(var)
                terms.append(var * depot["pull_out"][i])
            if depot["pull_in"][i] is not None:
                var = m.new_bool_var(f"pull_in_{k}_{i}")
                outgoing[i].append(var)
                terms.append(var * depot["pull_in"][i])
        for connection in p.connections:
            i, j = connection["from"], connection["to"]
            var = m.new_bool_var(f"arc_{k}_{i}_{j}")
            arcs[i, j] = var
            outgoing[i].append(var)
            incoming[j].append(var)
            terms.append(var * connection["cost"])
        for i in trips:
            served = m.new_bool_var(f"covered_{k}_{i}")
            m.add(sum(incoming[i]) == served)
            m.add(sum(outgoing[i]) == served)
            cover[i].append(served)
        m.add(sum(starts.values()) <= depot["capacity"])
        variables.append((starts, arcs))
    for choices in cover:
        m.add_exactly_one(choices)
    m.minimize(sum(terms))

    def decode(solver):
        routes = []
        for k, (starts, arcs) in enumerate(variables):
            successor = {i: j for (i, j), var in arcs.items() if solver.value(var)}
            for i, var in starts.items():
                if not solver.value(var):
                    continue
                trips = [i]
                while trips[-1] in successor:
                    trips.append(successor[trips[-1]])
                routes.append(dict(depot=k, return_depot=k, trips=trips))
        return dict(routes=routes)

    return m, decode, 1


MODELS["depot_routes"] = (depot_case, depot_cp, depot_cost)
