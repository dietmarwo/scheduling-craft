"""Generated baggage and berth/crane resource controls."""

from collections import defaultdict
from itertools import product
from math import floor
from random import Random

from scheduling_craft import terminal


def crane_case(seed):
    rng = Random(seed)
    horizon = 18
    vessels = []
    for _ in range(rng.randint(5, 8)):
        first = rng.randrange(0, 8)
        vessels.append(dict(start_window=[first, first + rng.randint(5, 9)],
                            preferred_berth=rng.randrange(3), preferred_start=first + rng.randrange(4),
                            profiles=[[rng.randint(1, 3)], [1, rng.randint(1, 2)]]))
    return terminal.CraneProfile(horizon, 3, 5, [[0, 18], [1, 18], [0, 16]],
                                 vessels, rng.randint(2, 5), rng.randint(1, 2))


def crane_cost(p, solution):
    shared = [0] * p.horizon
    occupied = set()
    objective = 0
    for v, place in zip(p.vessels, solution["placements"], strict=True):
        b, time, i = (place[k] for k in ("berth", "start", "profile"))
        lower, upper = p.berth_windows[b]
        assert lower <= time and v["start_window"][0] <= time < v["start_window"][1]
        objective += (p.berth_weight * abs(b - v["preferred_berth"])
                      + p.time_weight * abs(time - v["preferred_start"]))
        for cranes in v["profiles"][i]:
            end = time + p.steps_per_shift - time % p.steps_per_shift
            for tick in range(time, end):
                assert tick < upper and (b, tick) not in occupied
                occupied.add((b, tick))
                shared[tick] += cranes
            time = end
    assert max(shared) <= p.crane_capacity
    return objective


def crane_cp(p, cp):
    m = cp.CpModel()
    shared = defaultdict(list)
    occupied = defaultdict(list)
    options, terms = [], []
    for j, v in enumerate(p.vessels):
        row = []
        for b, (open_, close) in enumerate(p.berth_windows):
            for t in range(max(open_, v["start_window"][0]), v["start_window"][1]):
                for i, profile in enumerate(v["profiles"]):
                    shift = t // p.steps_per_shift
                    end = (shift + len(profile)) * p.steps_per_shift
                    if end > close:
                        continue
                    take = m.new_bool_var(f"place_{j}_{b}_{t}_{i}")
                    for tick in range(t, end):
                        occupied[b, tick].append(take)
                        shared[tick].append(profile[tick // p.steps_per_shift - shift] * take)
                    row.append((take, dict(berth=b, start=t, profile=i)))
                    terms.append(take * (p.berth_weight * abs(b - v["preferred_berth"])
                                         + p.time_weight * abs(t - v["preferred_start"])))
        options.append(row)
        m.add_exactly_one(v for v, _ in row)
    for choices in occupied.values():
        m.add_at_most_one(choices)
    for choices in shared.values():
        m.add(sum(choices) <= p.crane_capacity)
    m.minimize(sum(terms))
    return m, lambda s: {"placements": [next(a for v, a in row if s.value(v)) for row in options]}, 1


def baggage_case(seed):
    rng = Random(seed)
    flights = []
    for _ in range(rng.randint(4, 7)):
        earliest = rng.randint(0, 6)
        flights.append(dict(earliest=earliest, latest=earliest + 2, end=earliest + 6,
                            containers=rng.randint(1, 2), station_bounds=[[1, 2], [1, 2], [1, 1]],
                            arrivals=[rng.randint(3, 9), rng.randint(1, 6), rng.randint(0, 3)]))
    return terminal.Baggage(12, [dict(stations=4, parking=5, belt=rng.randint(7, 10)) for _ in range(3)],
                            flights, [12] * 12, 3, 1, 3, [[0, 4], [5, 10]],
                            rng.choice([0.15, 0.25, 0.35]), [0.2, 0.4, 0.8], [2, 4, 9])


def baggage_profile(p, flight, assignment):
    c, stations, start, depletion = (assignment[k] for k in ("carousel", "stations", "start", "depletion"))
    low, high = flight["station_bounds"][c]
    assert low <= stations <= high and flight["earliest"] <= start <= flight["latest"]
    assert start <= depletion < flight["end"] - p.depletion_offset
    store = belt = 0
    arrivals = dict(enumerate(flight["arrivals"], flight["earliest"]))
    rows = []
    for tick in range(flight["earliest"], flight["end"]):
        arriving = arrivals.get(tick, 0)
        if tick < start:
            store += arriving
            rows.append((tick, 0, 0, 0, store))
        else:
            moved = min(store, p.depletion_rate) if tick >= depletion else 0
            store -= moved
            belt = max(0, belt + arriving + moved - stations * p.working_rate)
            rows.append((tick, stations, flight["containers"], belt, store))
    return rows if store == belt == 0 else None


def baggage_cost(p, solution):
    usage = defaultdict(lambda: [0, 0, 0])
    storage = [0] * p.periods
    for flight, assignment in zip(p.flights, solution["assignments"], strict=True):
        profile = baggage_profile(p, flight, assignment)
        assert profile is not None
        for t, stations, park, bags, store in profile:
            load = usage[assignment["carousel"], t]
            load[0] += stations
            load[1] += park
            load[2] += bags
            storage[t] += store
    assert all(a <= b for a, b in zip(storage, p.storage_capacity))
    thresholds = {(x["carousel"], x["peak"]): x["threshold"] for x in solution["indicators"]}
    assert len(thresholds) == len(solution["indicators"])
    for c, limits in enumerate(p.carousels):
        for t in range(p.periods):
            assert usage[c, t][0] <= limits["stations"] and usage[c, t][1] <= limits["parking"]
        for peak, (lo, hi) in enumerate(p.peaks):
            cap = p.target
            if (c, peak) in thresholds:
                cap += p.thresholds[thresholds[c, peak]]
            assert max(usage[c, t][2] for t in range(lo, hi + 1)) / limits["belt"] <= cap + 1e-9
    return sum(p.penalties[k] for k in thresholds.values())


def baggage_cp(p, cp):
    m = cp.CpModel()
    usage, storage = defaultdict(list), defaultdict(list)
    options = []
    for j, f in enumerate(p.flights):
        row = []
        for c, (low, high) in enumerate(f["station_bounds"]):
            for stations, start in product(range(low, high + 1), range(f["earliest"], f["latest"] + 1)):
                for depletion in range(start, f["end"] - p.depletion_offset):
                    a = dict(carousel=c, stations=stations, start=start, depletion=depletion)
                    profile = baggage_profile(p, f, a)
                    if profile is None:
                        continue
                    take = m.new_bool_var(f"flight_{j}_{len(row)}")
                    for t, staff, park, bags, store in profile:
                        for field, value in enumerate((staff, park, bags)):
                            if value:
                                usage[c, t, field].append(value * take)
                        if store:
                            storage[t].append(store * take)
                    row.append((take, a))
        m.add_exactly_one(take for take, _ in row)
        options.append(row)
    for t, cap in enumerate(p.storage_capacity):
        m.add(sum(storage[t]) <= cap)
    levels, terms = [], []
    for c, limits in enumerate(p.carousels):
        for t in range(p.periods):
            m.add(sum(usage[c, t, 0]) <= limits["stations"])
            m.add(sum(usage[c, t, 1]) <= limits["parking"])
        for peak, (lo, hi) in enumerate(p.peaks):
            indicators = [m.new_bool_var(f"cap_{c}_{peak}_{k}") for k in range(len(p.thresholds) + 1)]
            m.add_exactly_one(indicators)
            for k, (take, slack) in enumerate(zip(indicators, [0, *p.thresholds])):
                for t in range(lo, hi + 1):
                    m.add(sum(usage[c, t, 2]) <= floor(limits["belt"] * (p.target + slack + 1e-9))
                          ).only_enforce_if(take)
                if k:
                    terms.append(p.penalties[k - 1] * take)
                    levels.append((take, dict(carousel=c, peak=peak, threshold=k - 1)))
    m.minimize(sum(terms))
    return m, lambda s: dict(assignments=[next(a for v, a in row if s.value(v)) for row in options],
                             indicators=[a for v, a in levels if s.value(v)]), 1


MODELS = {
    "baggage": (baggage_case, baggage_cp, baggage_cost),
    "crane_profile": (crane_case, crane_cp, crane_cost),
}


def lock_case(seed):
    rng = Random(seed)
    ships = [dict(width=rng.randint(4, 6), length=rng.randint(7, 12),
                  arrival=rng.randint(0, 12), penalty=rng.randint(1, 12),
                  lock_allowed=i % 4 != 0, moor_to=[],
                  berth_times=[rng.randint(2, 8), None if i % 3 == 0 else rng.randint(3, 7)])
             for i in range(rng.randint(4, 7))]
    return terminal.LockQuay(10, 12, 0, 5, 5, 48, "flow_time", ships,
                             [dict(open=0, close=48), dict(open=3, close=36)])


def lock_cost(p, solution):
    completed = []
    score = 0
    prior_arrival, last = 0, p.lock_open - p.lock_spacing + p.lock_duration
    for lock in solution["lockages"]:
        end = lock["completion"]
        assert last + p.lock_spacing <= end <= p.horizon and end - p.lock_duration >= p.lock_open
        rects = []
        arrivals = []
        for x in lock["placements"]:
            j = x["ship"]
            ship = p.ships[j]
            assert ship["lock_allowed"] and prior_arrival <= ship["arrival"] <= end - p.lock_duration
            assert x["mooring"] in ("left_wall", "right_wall")
            assert abs(x["x"] - (0 if x["mooring"] == "left_wall" else p.chamber_width - ship["width"])) < 1e-8
            rectangle = (x["x"], x["y"], x["x"] + ship["width"], x["y"] + ship["length"])
            a, b, c, d = rectangle
            assert 0 <= a < c <= p.chamber_width and 0 <= b < d <= p.chamber_length
            assert all(c <= e or g <= a or d <= f or h <= b for e, f, g, h in rects)
            rects.append(rectangle)
            completed.append(j)
            arrivals.append(ship["arrival"])
            score += end - ship["arrival"]
        prior_arrival, last = max(arrivals), end
    for b, order in enumerate(solution["berth_orders"]):
        end = p.berths[b]["open"]
        for j in order:
            ship = p.ships[j]
            end = max(end, ship["arrival"]) + ship["berth_times"][b]
            assert end <= min(p.horizon, p.berths[b]["close"])
            completed.append(j)
            score += end - ship["arrival"] + ship["penalty"]
    assert sorted(completed) == list(range(len(p.ships)))
    return score


def lock_cp(p, cp):
    from itertools import combinations

    m = cp.CpModel()
    n = len(p.ships)
    covers = [[] for _ in range(n)]
    terms = []
    lock_groups = []
    by_time = defaultdict(list)
    lockable = [j for j, ship in enumerate(p.ships) if ship["lock_allowed"]]
    # In this generated family every ship exceeds half the chamber length.
    # At most two can share a lockage because three widths exceed its width.
    for count in (1, 2):
        for group in combinations(lockable, count):
            if sum(p.ships[j]["width"] for j in group) > p.chamber_width:
                continue
            arrivals = [p.ships[j]["arrival"] for j in group]
            for t in range(max(p.lock_open, max(arrivals)) + p.lock_duration, p.horizon + 1):
                var = m.new_bool_var(f"lock_{group}_{t}")
                for j in group:
                    covers[j].append(var)
                for tick in range(t, t + p.lock_spacing):
                    by_time[tick].append(var)
                terms.append(var * (t * count - sum(arrivals)))
                lock_groups.append((var, t, group, min(arrivals), max(arrivals)))
    for row in by_time.values():
        m.add_at_most_one(row)
    ordered = sorted(lock_groups, key=lambda option: option[1])
    for i, (v, tick, group, _, last) in enumerate(ordered):
        for u, tick2, group2, first2, _ in ordered[i + 1:]:
            if tick != tick2 and last > first2 and set(group).isdisjoint(group2):
                m.add_bool_or([v.Not(), u.Not()])
    berth_arcs = []
    for b, berth in enumerate(p.berths):
        ids = [j for j in range(n) if p.ships[j]["berth_times"][b] is not None]
        chosen = {j: m.new_bool_var(f"berth_{b}_{j}") for j in ids}
        dummy = n
        empty = m.new_bool_var(f"empty_berth_{b}")
        arcs = [(dummy, dummy, empty)]
        end = {j: m.new_int_var(0, min(p.horizon, berth["close"]), f"end_{b}_{j}") for j in ids}
        for j in ids:
            ship = p.ships[j]
            duration = ship["berth_times"][b]
            covers[j].append(chosen[j])
            arcs.extend([(j, j, chosen[j].Not()), (j, dummy, m.new_bool_var(f"last_{b}_{j}"))])
            root = m.new_bool_var(f"first_{b}_{j}")
            arcs.append((dummy, j, root))
            m.add(end[j] == 0).only_enforce_if(chosen[j].Not())
            m.add(end[j] == max(berth["open"], ship["arrival"]) + duration).only_enforce_if(root)
            terms.extend([end[j], (ship["penalty"] - ship["arrival"]) * chosen[j]])
            for i in ids:
                if i == j:
                    continue
                var = m.new_bool_var(f"precede_{b}_{i}_{j}")
                arcs.append((i, j, var))
                earliest = m.new_int_var(0, p.horizon, f"earliest_{b}_{i}_{j}")
                m.add_max_equality(earliest, [end[i], ship["arrival"]])
                m.add(end[j] == earliest + duration).only_enforce_if(var)
        # Empty berth is the only case allowed when the dummy loops.
        for var in chosen.values():
            m.add_implication(var, empty.Not())
        m.add_circuit(arcs)
        berth_arcs.append(arcs)
    for row in covers:
        m.add_exactly_one(row)
    m.minimize(sum(terms))

    def decode(solver):
        lockages = []
        for v, tick, group, _, _ in ordered:
            if not solver.value(v):
                continue
            placements = [dict(ship=j, y=0, x=0 if k == 0 else p.chamber_width - p.ships[j]["width"],
                               mooring="left_wall" if k == 0 else "right_wall")
                          for k, j in enumerate(group)]
            lockages.append(dict(completion=tick, placements=placements))
        berth_orders = []
        for arcs in berth_arcs:
            next_ship = {i: j for i, j, v in arcs if solver.value(v)}
            j = next_ship[n]
            order = []
            while j != n:
                order.append(j)
                j = next_ship[j]
            berth_orders.append(order)
        return dict(lockages=lockages, berth_orders=berth_orders)

    return m, decode, 1


MODELS["lock_quay"] = (lock_case, lock_cp, lock_cost)


def gantry_case(seed):
    rng = Random(seed)
    rail = rng.randint(5, 8)
    return terminal.Gantry(rail, rng.randint(1, 2), [0, rng.randrange(2, rail)],
                           [rng.randrange(2, rail), rail],
                           [dict(source=rng.randrange(1, rail), earliest_finish=0, deadline=50),
                            dict(source=rng.randrange(1, rail), earliest_finish=rng.randint(5, 12), deadline=62)])


def gantry_cost(p, solution):
    pos = solution["positions"]
    assert pos[0] == p.initial
    assert all(0 <= a < b <= p.end_slot for a, b in pos)
    assert all(all(abs(x - y) <= 1 for x, y in zip(a, b)) for a, b in zip(pos, pos[1:]))
    right_spans = []

    def serve(at, crane, slot):
        end = at + p.service
        assert end < len(pos) and all(pos[t][crane] == slot for t in range(at, end + 1))
        return end

    previous = finish = 0
    for target, event in zip(p.targets, solution["seaside"], strict=True):
        lift, drop, slot = (event[k] for k in ("lift", "drop", "slot"))
        assert 0 < slot < p.end_slot and lift >= previous and serve(lift, 0, 0) <= drop
        previous = serve(drop, 0, slot)
        at = previous
        if event["transfer"] is not None:
            handoff, delivery = (event["transfer"][k] for k in ("lift", "drop"))
            assert slot < target and previous <= handoff and serve(handoff, 1, slot) <= delivery
            at = serve(delivery, 1, target)
            right_spans.append((handoff, at))
        else:
            assert slot == target
        finish = max(finish, at)
    required = min((job["deadline"] for job in p.landside if job["deadline"] > finish), default=None)
    serves_next = required is None
    for job, event in zip(p.landside, solution["landside"], strict=True):
        if event is None:
            assert job["deadline"] > finish
            continue
        assert serve(event["lift"], 1, job["source"]) <= event["drop"]
        done = serve(event["drop"], 1, p.end_slot)
        assert job["earliest_finish"] <= done <= job["deadline"]
        right_spans.append((event["lift"], done))
        serves_next |= job["deadline"] == required
    assert serves_next
    spans = sorted(right_spans)
    assert all(a[1] <= b[0] for a, b in zip(spans, spans[1:]))
    return finish


def gantry_cp(p, cp):
    m = cp.CpModel()
    horizon = max(j["deadline"] for j in p.landside)
    positions = [[m.new_int_var(0, p.end_slot, f"crane_{c}_{t}") for t in range(horizon + 1)]
                 for c in range(2)]
    for i in range(2):
        m.add(positions[i][0] == p.initial[i])
        for a, b in zip(positions[i], positions[i][1:]):
            m.add_linear_constraint(b - a, -1, 1)
    for a, b in zip(*positions):
        m.add(a < b)

    def service(label, crane, slot, present=None):
        start = m.new_int_var(0, horizon - p.service, f"{label}_start")
        for d in range(p.service + 1):
            if present is None:
                m.add_element(start + d, positions[crane], slot)
                continue
            index = m.new_int_var(0, horizon + 1, f"{label}_{d}_index")
            target = m.new_int_var(0, p.end_slot, f"{label}_{d}_slot")
            m.add(index == start + d).only_enforce_if(present)
            m.add(index == horizon + 1).only_enforce_if(present.Not())
            m.add(target == slot).only_enforce_if(present)
            m.add_element(index, [*positions[crane], 0], target)
        return start

    def right_container(label, origin, target, present):
        lift = service(label + "_lift", 1, origin, present)
        drop = service(label + "_drop", 1, target, present)
        m.add(drop >= lift + p.service).only_enforce_if(present)
        duration = m.new_int_var(0, horizon, f"{label}_duration")
        interval = m.new_optional_interval_var(lift, duration, drop + p.service, present, label)
        return lift, drop, interval

    previous = 0
    right_work, finishes, seaside, landside = [], [], [], []
    for i, target in enumerate(p.targets):
        label = f"sea_{i}"
        relay = m.new_bool_var(f"{label}_transfer")
        slot = m.new_int_var(1, min(p.end_slot - 1, target), f"{label}_slot")
        lift = service(label + "_lift", 0, 0)
        drop = service(label + "_drop", 0, slot)
        m.add(lift >= previous)
        m.add(drop >= lift + p.service)
        previous = drop + p.service
        m.add(slot < target).only_enforce_if(relay)
        m.add(slot == target).only_enforce_if(relay.Not())
        handoff, delivery, interval = right_container(label + "_relay", slot, target, relay)
        m.add(handoff >= previous).only_enforce_if(relay)
        finish = m.new_int_var(0, horizon, f"{label}_finish")
        m.add(finish == previous).only_enforce_if(relay.Not())
        m.add(finish == delivery + p.service).only_enforce_if(relay)
        right_work.append(interval)
        finishes.append(finish)
        seaside.append((lift, drop, slot, relay, handoff, delivery))
    makespan = m.new_int_var(0, horizon, "makespan")
    m.add_max_equality(makespan, finishes)
    deadlines = defaultdict(list)
    for i, job in enumerate(p.landside):
        present = m.new_bool_var(f"land_{i}_present")
        lift, drop, interval = right_container(f"land_{i}", job["source"], p.end_slot, present)
        m.add_linear_constraint(drop + p.service, job["earliest_finish"], job["deadline"]
                                ).only_enforce_if(present)
        deadlines[job["deadline"]].append(present)
        right_work.append(interval)
        landside.append((present, lift, drop))
    previous_due = None
    for deadline, group in sorted(deadlines.items()):
        due = m.new_bool_var(f"due_{deadline}")
        m.add(makespan >= deadline).only_enforce_if(due)
        m.add(makespan < deadline).only_enforce_if(due.Not())
        for present in group:
            m.add_implication(due, present)
        if previous_due is None:
            m.add_bool_or(group)
        else:
            m.add_bool_or(group).only_enforce_if(previous_due)
        previous_due = due
    m.add_no_overlap(right_work)
    m.minimize(makespan)

    def decode(solver):
        val = solver.value
        return dict(positions=[[val(a), val(b)] for a, b in zip(*positions)],
                    seaside=[dict(lift=val(a), drop=val(b), slot=val(c),
                                  transfer=dict(lift=val(e), drop=val(f)) if val(d) else None)
                             for a, b, c, d, e, f in seaside],
                    landside=[dict(lift=val(b), drop=val(c)) if val(a) else None for a, b, c in landside])

    return m, decode, 1


MODELS["gantry"] = (gantry_case, gantry_cp, gantry_cost)


def cyclic_case(seed):
    rng = Random(seed)
    n = rng.randint(4, 6)
    periods = 10
    vessels = []
    for i in range(n):
        lo = rng.randint(7, 9) if i == 0 else rng.randint(0, 6)
        vessels.append(dict(feasible_window=[lo, lo + rng.randint(4, 6)],
                            expected_window=[lo + 1, lo + 3], time_weight=rng.randint(2, 9),
                            loading=2 * rng.randint(3, 8), unloading=rng.randint(2, 6),
                            yard_blocks=rng.randint(1, 2), profiles=[[1, 2, 1], [3, 2]]))
    return terminal.CyclicBerth([rng.randint(4, 6) for _ in range(periods)],
                                 [[rng.randint(1, 11) for _ in range(3)] for _ in range(2 * n)],
                                 [rng.randint(1, 9) for _ in range(3)], .125, vessels)


def cyclic_cost(p, solution):
    periods = len(p.crane_capacity)
    cranes = [0] * periods
    occupied, blocks = set(), set()
    score = 0
    for v, place, yard in zip(p.vessels, solution["placements"], solution["yard"], strict=True):
        berth, start, mode = (place[k] for k in ("berth", "start", "profile"))
        assert 0 <= berth < len(p.unloading_distances) and 0 <= mode < len(v["profiles"])
        assert all(0 <= j < len(p.loading_distances) for j in yard)
        profile = v["profiles"][mode]
        end = start + len(profile)
        assert v["feasible_window"][0] <= start < periods and end <= v["feasible_window"][1]
        assert len(yard) == len(set(yard)) == v["yard_blocks"] and blocks.isdisjoint(yard)
        blocks.update(yard)
        for t, amount in enumerate(profile, start):
            period = t % periods
            assert (berth, period) not in occupied
            occupied.add((berth, period))
            cranes[period] += amount
        score += v["time_weight"] * (max(0, v["expected_window"][0] - start) +
                                     max(0, end - v["expected_window"][1]))
        loading = 0
        if yard:
            distance = sum(p.loading_distances[j][berth] for j in yard)
            loading = distance * v["loading"] / v["yard_blocks"]
        unloading = p.unloading_distances[berth] * v["unloading"]
        score += p.transport_weight * (loading + unloading)
    assert all(a <= b for a, b in zip(cranes, p.crane_capacity))
    return score


class UnsafeCyclicCostScale(ValueError):
    pass


def cyclic_cp(p, cp):
    from fractions import Fraction
    from math import lcm

    # JSON cost coefficients are interpreted by their shortest decimal spelling.
    # Bound the total integer objective so the solver's double-valued reports
    # also represent every objective exactly.
    def decimal(value):
        return Fraction(str(value))

    transport = decimal(p.transport_weight)
    m = cp.CpModel()
    horizon = len(p.crane_capacity)
    occupied, cranes, yard = defaultdict(list), defaultdict(list), defaultdict(list)
    placement, yards, objective = [], [], []
    for i, v in enumerate(p.vessels):
        vessel, selections = [], []
        time_weight = decimal(v["time_weight"])
        for b, distance in enumerate(p.unloading_distances):
            berth_vars = []
            unloading = transport * decimal(distance) * decimal(v["unloading"])
            for t in range(v["feasible_window"][0], min(horizon, v["feasible_window"][1])):
                for k, profile in enumerate(v["profiles"]):
                    end = t + len(profile)
                    if end > v["feasible_window"][1]:
                        continue
                    take = m.new_bool_var(f"place_{i}_{b}_{t}_{k}")
                    vessel.append((take, dict(berth=b, start=t, profile=k)))
                    berth_vars.append(take)
                    for time, q in enumerate(profile, t):
                        occupied[b, time % horizon].append(take)
                        if q:
                            cranes[time % horizon].append(take * q)
                    early = max(0, v["expected_window"][0] - t)
                    late = max(0, end - v["expected_window"][1])
                    objective.append((time_weight * (early + late) + unloading, take))
            block_vars = []
            count = v["yard_blocks"]
            blocks = p.loading_distances if count else ()
            for j, distances in enumerate(blocks):
                take = m.new_bool_var(f"yard_{i}_{b}_{j}")
                block_vars.append(take)
                yard[j].append(take)
                loading = transport * decimal(distances[b]) * decimal(v["loading"]) / count
                objective.append((loading, take))
                selections.append((take, j))
            m.add(sum(block_vars) == count * sum(berth_vars))
        m.add_exactly_one(v for v, _ in vessel)
        placement.append(vessel)
        yards.append(selections)
    for row in [*occupied.values(), *yard.values()]:
        m.add_at_most_one(row)
    for t, cap in enumerate(p.crane_capacity):
        m.add(sum(cranes[t]) <= cap)
    scale = lcm(*(cost.denominator for cost, _ in objective))
    terms = [(int(cost * scale), take) for cost, take in objective]
    if scale > 2**53 or sum(abs(cost) for cost, _ in terms) > 2**53:
        raise UnsafeCyclicCostScale("cyclic berth costs exceed safe exact CP-SAT scaling")
    m.minimize(sum(cost * take for cost, take in terms))

    def decode(solver):
        return dict(placements=[next(a for var, a in row if solver.value(var)) for row in placement],
                    yard=[[j for var, j in row if solver.value(var)] for row in yards])

    return m, decode, scale


MODELS["cyclic_berth"] = (cyclic_case, cyclic_cp, cyclic_cost)


def air_case(seed):
    rng = Random(seed)
    n = rng.randint(6, 9)
    flights = [dict(origin=i % 2, destination=1 - i % 2, requested=2 + 2 * (i // 2),
                    duration=2, shortest=1, longest=3, delays=[2, 3],
                    costs=[rng.randint(1, 4), rng.randint(1, 4)]) for i in range(n)]
    return terminal.AirTraffic(flights, 2, [[0, 3, 1]], [[1, n - 2, 1]],
                               [[[[1, 1, 3]], [[1, 1, 2], [1, 0, 1]]] for _ in range(2)],
                               [dict(probability=.5, condition=[[0] * 16 for _ in range(2)]),
                                dict(probability=.5, condition=[[rng.randrange(2) for _ in range(16)]
                                                               for _ in range(2)])],
                               .5)


def air_cost(p, solution):
    departures = solution["departures"]
    horizon = len(p.scenarios[0]["condition"][0])
    score = 0
    for t, flight in zip(departures, p.flights, strict=True):
        assert 0 <= t and t + flight["duration"] < horizon
        assert abs(t - flight["requested"]) <= p.displacement
        score += p.rho * abs(t - flight["requested"])
    for i, j, lag in [*p.aircraft, *p.passengers]:
        assert departures[i] + p.flights[i]["duration"] + lag <= departures[j]
    for scenario, operated in zip(p.scenarios, solution["operated"], strict=True):
        departures_at, arrivals_at = defaultdict(int), defaultdict(int)
        for flight, plan, (d, a) in zip(p.flights, departures, operated, strict=True):
            planned_arrival = plan + flight["duration"]
            assert 0 <= d < horizon and 0 <= a < horizon
            assert plan <= d <= plan + flight["delays"][0] and a <= planned_arrival + flight["delays"][1]
            assert flight["shortest"] <= a - d <= flight["longest"]
            score += (1 - p.rho) * scenario["probability"] * (
                (d - plan) * flight["costs"][0] + max(0, a - planned_arrival) * flight["costs"][1])
            departures_at[flight["origin"], d] += 1
            arrivals_at[flight["destination"], a] += 1
        for k, conditions in enumerate(scenario["condition"]):
            for t, condition in enumerate(conditions):
                for x, y, cap in p.envelopes[k][condition]:
                    assert x * departures_at[k, t] + y * arrivals_at[k, t] <= cap
        for i, j, lag in p.aircraft:
            assert operated[j][0] >= operated[i][1] + lag
    return score


def air_cp(p, cp):
    m = cp.CpModel()
    horizon = len(p.scenarios[0]["condition"][0])
    planned, terms = [], []
    for j, f in enumerate(p.flights):
        t = m.new_int_var(max(0, f["requested"] - p.displacement),
                          min(horizon - 1 - f["duration"], f["requested"] + p.displacement), f"planned_{j}")
        displacement = m.new_int_var(0, p.displacement, f"displacement_{j}")
        m.add_abs_equality(displacement, t - f["requested"])
        terms.append(2 * displacement)
        planned.append(t)
    for i, j, lag in [*p.aircraft, *p.passengers]:
        m.add(planned[i] + p.flights[i]["duration"] + lag <= planned[j])
    operations = []
    for s, scenario in enumerate(p.scenarios):
        departures, arrivals = defaultdict(list), defaultdict(list)
        times = []
        for j, (f, t) in enumerate(zip(p.flights, planned)):
            choices = []
            d = m.new_int_var(0, horizon - 1, f"actual_departure_{s}_{j}")
            a = m.new_int_var(0, horizon - 1, f"actual_arrival_{s}_{j}")
            for start in range(horizon):
                for end in range(start + f["shortest"], min(horizon, start + f["longest"] + 1)):
                    take = m.new_bool_var(f"operation_{s}_{j}_{start}_{end}")
                    choices.append((take, start, end))
                    departures[f["origin"], start].append(take)
                    arrivals[f["destination"], end].append(take)
            m.add_exactly_one(v for v, _, _ in choices)
            m.add(d == sum(v * i for v, i, _ in choices))
            m.add(a == sum(v * i for v, _, i in choices))
            m.add_linear_constraint(d - t, 0, f["delays"][0])
            delta = m.new_int_var(0, f["delays"][1], f"arrival_delay_{s}_{j}")
            m.add_max_equality(delta, [0, a - t - f["duration"]])
            terms.extend([(d - t) * f["costs"][0], delta * f["costs"][1]])
            times.append((d, a))
        for k, conditions in enumerate(scenario["condition"]):
            for t, condition in enumerate(conditions):
                for x, y, cap in p.envelopes[k][condition]:
                    m.add(x * sum(departures[k, t]) + y * sum(arrivals[k, t]) <= cap)
        for i, j, lag in p.aircraft:
            m.add(times[j][0] >= times[i][1] + lag)
        operations.append(times)
    m.minimize(sum(terms))
    return m, lambda s: dict(departures=[s.value(t) for t in planned],
                             operated=[[[s.value(a), s.value(b)] for a, b in row] for row in operations]), 4


def quay_case(seed):
    rng = Random(seed)
    ports = [dict(length=8, fixed=[dict(position=2, length=3, start=2, duration=4)]),
             dict(length=9, fixed=[dict(position=4, length=4, start=5, duration=3)])]
    ships = []
    for i in range(rng.randint(3, 5)):
        calls = []
        for k in range(2):
            calls.append(dict(port=(i + k) % 2, ideal_position=rng.randint(1, 5),
                              minimum_handling=rng.randint(2, 3), earliest=3 * k + rng.randint(0, 3),
                              expected_finish=8 + 5 * k, latest_finish=12 + 6 * k))
        ships.append(dict(length=rng.randint(2, 4), calls=calls,
                          sailing=[[dict(duration=2, cost=rng.randint(3, 7)), dict(duration=4, cost=1)]]))
    return terminal.QuayCalls(ports, ships, .25, 2, 2, 3, 5)


def quay_cost(p, solution):
    from itertools import combinations
    from math import isfinite

    rectangles = [[(x["position"], x["position"] + x["length"], x["start"], x["start"] + x["duration"])
                   for x in port["fixed"]] for port in p.ports]
    score = 0
    for ship, route in zip(p.ships, solution["routes"], strict=True):
        assert len(route["speeds"]) == len(ship["sailing"])
        prev = None
        for k, (call, visit) in enumerate(zip(ship["calls"], route["visits"], strict=True)):
            x, t = visit["position"], visit["start"]
            assert isfinite(x) and isfinite(t)
            right = x + ship["length"]
            time = call["minimum_handling"] * (1 + p.position_factor * abs(x - call["ideal_position"]))
            end = t + time
            assert x >= -1e-8 and right <= p.ports[call["port"]]["length"] + 1e-8
            assert t >= call["earliest"] - 1e-8
            score += (p.handling_weight * time + p.delay_weight * max(0, end - call["expected_finish"])
                      + p.late_weight * max(0, end - call["latest_finish"]))
            if prev is not None:
                options = ship["sailing"][k - 1]
                speed = route["speeds"][k - 1]
                assert type(speed) is int and 0 <= speed < len(options)
                sail = options[speed]
                arrival = prev + sail["duration"]
                assert t >= arrival - 1e-8
                score += sail["cost"] + p.waiting_weight * max(0, t - arrival)
            prev = end
            rectangles[call["port"]].append((x, right, t, end))
    for rows in rectangles:
        for (x, right, t, end), (xx, rr, tt, ee) in combinations(rows, 2):
            assert right <= xx + 1e-8 or rr <= x + 1e-8 or end <= tt + 1e-8 or ee <= t + 1e-8
    assert isfinite(score)
    return score


def quay_cp(p, cp):
    m = cp.CpModel()
    # Half-unit berth grid and eighth-unit time grid preserve all durations
    # for generated inputs. The native model permits continuous positions.
    space, time = 2, 8
    horizon = 60 * time
    ports = [([], []) for _ in p.ports]
    for k, port in enumerate(p.ports):
        for i, rect in enumerate(port["fixed"]):
            ports[k][0].append(m.new_fixed_size_interval_var(rect["position"] * space, rect["length"] * space,
                                                            f"fixed_space_{k}_{i}"))
            ports[k][1].append(m.new_fixed_size_interval_var(rect["start"] * time, rect["duration"] * time,
                                                            f"fixed_time_{k}_{i}"))
    routes, terms = [], []
    for i, ship in enumerate(p.ships):
        visits, speeds = [], []
        previous = None
        for j, call in enumerate(ship["calls"]):
            b = call["port"]
            right = (p.ports[b]["length"] - ship["length"]) * space
            x = m.new_int_var(0, right, f"position_{i}_{j}")
            tick = m.new_int_var(call["earliest"] * time, horizon, f"start_{i}_{j}")
            finish = m.new_int_var(0, horizon, f"finish_{i}_{j}")
            diff = m.new_int_var(0, 2 * p.ports[b]["length"], f"displacement_{i}_{j}")
            m.add_abs_equality(diff, x - call["ideal_position"] * space)
            handling = call["minimum_handling"]
            dur = handling * time + int(handling * p.position_factor * time / space) * diff
            ports[b][0].append(m.new_fixed_size_interval_var(x, ship["length"] * space, f"space_{i}_{j}"))
            ports[b][1].append(m.new_interval_var(tick, dur, finish, f"time_{i}_{j}"))
            delay = m.new_int_var(0, horizon, f"delay_{i}_{j}")
            late = m.new_int_var(0, horizon, f"late_{i}_{j}")
            m.add_max_equality(delay, [0, finish - time * call["expected_finish"]])
            m.add_max_equality(late, [0, finish - time * call["latest_finish"]])
            terms.extend([p.handling_weight * dur, p.delay_weight * delay, p.late_weight * late])
            if previous is not None:
                leg = ship["sailing"][j - 1]
                speed = m.new_int_var(0, len(leg) - 1, f"speed_{i}_{j}")
                transit = m.new_int_var(0, horizon, f"sail_{i}_{j}")
                fuel = m.new_int_var(0, max(s["cost"] for s in leg) * time, f"fuel_{i}_{j}")
                m.add_element(speed, [s["duration"] * time for s in leg], transit)
                m.add_element(speed, [s["cost"] * time for s in leg], fuel)
                m.add(tick >= previous + transit)
                terms.extend([fuel, p.waiting_weight * (tick - previous - transit)])
                speeds.append(speed)
            previous = finish
            visits.append((x, tick))
        routes.append((visits, speeds))
    for rows in ports:
        m.add_no_overlap_2d(*rows)
    m.minimize(sum(terms))

    def decode(solver):
        return dict(routes=[dict(visits=[dict(position=solver.value(x) / space, start=solver.value(t) / time)
                                         for x, t in visits], speeds=[solver.value(v) for v in speeds])
                            for visits, speeds in routes])

    return m, decode, time


MODELS["air_traffic"] = (air_case, air_cp, air_cost)
MODELS["quay_calls"] = (quay_case, quay_cp, quay_cost, "cp_sat", "half-unit quay grid")
