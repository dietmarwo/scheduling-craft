"""PyJobShop project timing with resource and packing objective extensions."""

from random import Random

from scheduling_craft import project


def generated_temporal(seed):
    rng = Random(seed)
    durations = [0, *[rng.randint(1, 4) for _ in range(rng.randint(5, 8))], 0]
    target = len(durations) - 1
    deadline = sum(durations[1:]) - rng.randint(2, 4)
    lags = [(0, j, 0) for j in range(1, target)]
    lags += [(j, target, durations[j]) for j in range(1, target)]
    lags += [(1, 2, durations[1]), (2, 1, -durations[1] - 2), (3, 4, durations[3])]
    return rng, durations, lags, deadline


def calendar_case(seed):
    rng, durations, lags, deadline = generated_temporal(seed)
    resources = [dict(periods=[t for t in range(1, deadline + 1) if t % 3 == i],
                      capacity=rng.randint(9, 15), demands=[rng.randint(1, 3) for _ in durations])
                 for i in (1, 2)]
    return project.CalendarProject(durations, lags, deadline, resources)


def peak_case(seed):
    rng, durations, lags, deadline = generated_temporal(seed)
    return project.PeakCost(durations, [[rng.randint(1, 5), rng.randint(0, 5)] for _ in durations],
                            lags, deadline, [rng.randint(1, 5), rng.randint(1, 5)])


def temporal_cost(p, solution):
    starts = solution["start_times"]
    assert starts[0] == 0 and len(starts) == len(p.durations)
    events = list(zip(starts, p.durations, strict=True))
    assert all(0 <= t <= p.deadline - d for t, d in events)
    assert all(starts[j] - starts[i] >= delta for i, j, delta in p.lags)
    if p.model == "calendar_project":
        for resource in p.resources:
            consumption = sum(q * sum(start < t <= start + duration for t in resource["periods"])
                              for (start, duration), q in zip(events, resource["demands"], strict=True))
            assert consumption <= resource["capacity"]
        return starts[-1]
    for k, capacity in enumerate(solution["provision"]):
        for tick in range(p.deadline):
            assert sum(p.demands[j][k] for j, (start, duration) in enumerate(events)
                       if start <= tick < start + duration) <= capacity
    return sum(a * b for a, b in zip(solution["provision"], p.costs, strict=True))


def temporal_pyjobshop(p, cp):
    import pyjobshop as js
    from pyjobshop.solvers.ortools import CPModel

    data = js.Model()
    tasks = [data.add_task(latest_end=p.deadline, latest_start=0 if j == 0 else p.deadline)
             for j in range(len(p.durations))]
    for task, duration in zip(tasks, p.durations):
        data.add_mode(task, [], duration)
    for i, j, delta in p.lags:
        data.add_start_before_start(tasks[i], tasks[j], delay=delta)
    backend = CPModel(data.data())
    model = backend.model
    starts = [task.start for task in backend.variables.task_vars]
    provision = []
    if p.model == "calendar_project":
        for k, resource in enumerate(p.resources):
            consumption = []
            for j, (start, duration, demand) in enumerate(zip(starts, p.durations, resource["demands"])):
                possible = [demand * sum(t < tick <= t + duration for tick in resource["periods"])
                            for t in range(p.deadline + 1)]
                used = model.new_int_var(0, max(possible), f"used_{k}_{j}")
                model.add_element(start, possible, used)
                consumption.append(used)
            model.add(sum(consumption) <= resource["capacity"])
        model.minimize(starts[-1])
    else:
        for k in range(len(p.costs)):
            load = [row[k] for row in p.demands]
            capacity = model.new_int_var(0, sum(load), f"provision_{k}")
            intervals = [task.interval for task, duration in zip(backend.variables.task_vars, p.durations)
                         if duration > 0]
            demand = [q for q, duration in zip(load, p.durations) if duration > 0]
            model.add_cumulative(intervals, demand, capacity)
            provision.append(capacity)
        model.minimize(sum(q * cost for q, cost in zip(provision, p.costs)))

    def decode(solver):
        sol = {"start_times": [solver.value(t) for t in starts]}
        if provision:
            sol["provision"] = [solver.value(q) for q in provision]
        return sol

    return model, decode, 1


MODELS = {
    "calendar_project": (calendar_case, temporal_pyjobshop, temporal_cost, "pyjobshop"),
    "peak_cost": (peak_case, temporal_pyjobshop, temporal_cost, "pyjobshop"),
}


def lag_case(seed):
    rng = Random(seed)
    n = rng.randint(7, 10)
    cap = rng.randint(7, 10)
    return project.LagPacking([rng.randint(1, cap - 2) for _ in range(n)], cap, 7,
                              [{"from": n, "to": 0, "lag": 2},
                               {"from": 0, "to": 1, "lag": 1},
                               {"from": 1, "to": 0, "lag": -2},
                               {"from": 1, "to": n + 1, "lag": 2},
                               {"from": 2, "to": 3, "lag": 2}], 3)


def lag_cost(p, solution):
    from collections import Counter

    placements = solution["placements"]
    periods = []
    bins = Counter()
    for weight, item in zip(p.weights, placements, strict=True):
        t, k = item["period"], item["bin"]
        assert 1 <= t <= p.horizon and 0 <= k < p.bins_per_period
        periods.append(t)
        bins[t, k] += weight
    assert max(bins.values()) <= p.capacity
    times = [*periods, 0, p.horizon + 1]
    assert all(times[a["to"]] - times[a["from"]] >= a["lag"] for a in p.arcs)
    return len(bins)


def lag_pyjobshop(p, cp):
    import pyjobshop as js
    from pyjobshop.solvers.ortools import CPModel

    data = js.Model()
    tasks = [data.add_task(earliest_start=1, latest_start=p.horizon) for _ in p.weights]
    tasks.extend(data.add_task(earliest_start=t, latest_start=t) for t in (0, p.horizon + 1))
    for task in tasks:
        data.add_mode(task, [], 0)
    for arc in p.arcs:
        data.add_start_before_start(tasks[arc["from"]], tasks[arc["to"]], delay=arc["lag"])
    backend = CPModel(data.data())
    m = backend.model
    times = [task.start for task in backend.variables.task_vars]
    bins = {(t, k): m.new_bool_var(f"bin_{t}_{k}") for t in range(1, p.horizon + 1)
            for k in range(p.bins_per_period)}
    choices = [{(t, k): m.new_bool_var(f"item_{j}_{t}_{k}") for t, k in bins} for j in range(len(p.weights))]
    for j, row in enumerate(choices):
        m.add_exactly_one(row.values())
        m.add(times[j] == sum(t * var for (t, _), var in row.items()))
    for key, var in bins.items():
        m.add(sum(weight * row[key] for weight, row in zip(p.weights, choices)) <= p.capacity * var)
        m.add(sum(row[key] for row in choices) >= var)
    for t in range(1, p.horizon + 1):
        for k in range(p.bins_per_period - 1):
            m.add(bins[t, k] >= bins[t, k + 1])
    m.minimize(sum(bins.values()))

    def decode(solver):
        pairs = [next(key for key, var in row.items() if solver.value(var)) for row in choices]
        return dict(placements=[dict(period=t, bin=k) for t, k in pairs])

    return m, decode, 1


def uline_case(seed):
    rng = Random(seed)
    n = rng.randint(6, 8)
    times = [rng.randint(2, 9) for _ in range(n)]
    edges = [[i, j] for i in range(n) for j in range(i + 1, n) if rng.random() < .22]
    forward = [[rng.randint(0, 7) if i != j else 0 for j in range(n)] for i in range(n)]
    backward = [[rng.randint(0, 7) if i != j else 0 for j in range(n)] for i in range(n)]
    return project.ULine(times, 3, edges, forward, backward)


def uline_duration(p, row):
    from itertools import pairwise

    return (sum(p.processing_times[i] for i in row) + sum(p.forward_setup_times[i][j] for i, j in pairwise(row))
            + p.backward_setup_times[row[-1]][row[0]])


def uline_cost(p, solution):
    rows = solution["station_sequences"]
    order = [j for row in rows for j in row]
    assert len(rows) == p.stations and all(rows)
    assert sorted(order) == list(range(len(p.processing_times)))
    assert all(order.index(i) < order.index(j) for i, j in p.precedence)
    return max(uline_duration(p, row) for row in rows)


def uline_cp(p, cp):
    m = cp.CpModel()
    n = len(p.processing_times)
    station = [m.new_int_var(0, p.stations - 1, f"station_{i}") for i in range(n)]
    position = [m.new_int_var(0, n - 1, f"position_{i}") for i in range(n)]
    m.add_all_different(position)
    for a, b in p.precedence:
        m.add(position[a] < position[b])
    for i in range(n):
        for j in range(i):
            earlier = m.new_bool_var(f"before_{i}_{j}")
            m.add(position[i] < position[j]).only_enforce_if(earlier)
            m.add(position[i] > position[j]).only_enforce_if(earlier.Not())
            m.add(station[i] <= station[j]).only_enforce_if(earlier)
            m.add(station[i] >= station[j]).only_enforce_if(earlier.Not())
    cycle = m.new_int_var(0, sum(p.processing_times) + 8 * n, "cycle")
    durations = []
    for k in range(p.stations):
        arcs, terms = [], []
        nodes = range(n)
        dummy = n
        for i in nodes:
            active = m.new_bool_var(f"in_station_{k}_{i}")
            m.add(station[i] == k).only_enforce_if(active)
            m.add(station[i] != k).only_enforce_if(active.Not())
            arcs.append((i, i, active.Not()))
            start = m.new_bool_var(f"station_first_{k}_{i}")
            end = m.new_bool_var(f"station_last_{k}_{i}")
            arcs.extend([(dummy, i, start), (i, dummy, end)])
            terms.append(p.processing_times[i] * active)
        # The last-to-first return setup is selected by the two depot arcs.
        for i in nodes:
            for j in nodes:
                if i != j:
                    edge = m.new_bool_var(f"station_step_{k}_{i}_{j}")
                    arcs.append((i, j, edge))
                    m.add(position[j] == position[i] + 1).only_enforce_if(edge)
                    terms.append(p.forward_setup_times[i][j] * edge)
                end = arcs[3 * i + 2][2]
                start = arcs[3 * j + 1][2]
                return_ = m.new_bool_var(f"return_{k}_{i}_{j}")
                m.add(return_ <= start)
                m.add(return_ <= end)
                m.add(return_ >= start + end - 1)
                terms.append(p.backward_setup_times[i][j] * return_)
        m.add_circuit(arcs)
        durations.append(sum(terms))
    m.add_max_equality(cycle, durations)
    m.minimize(cycle)

    def decode(solver):
        rows = [[] for _ in range(p.stations)]
        for j in sorted(range(n), key=lambda j: solver.value(position[j])):
            rows[solver.value(station[j])].append(j)
        return dict(station_sequences=rows)

    return m, decode, 1


MODELS["lag_packing"] = (lag_case, lag_pyjobshop, lag_cost, "pyjobshop")
MODELS["u_line"] = (uline_case, uline_cp, uline_cost)


def order_case(seed):
    rng = Random(seed)
    n = rng.randint(5, 8)
    return project.OrderWindows([rng.randint(4, 9) for _ in range(n)], rng.randint(2, 5),
                                [dict(work=rng.randint(5, 13), release=rng.randint(0, 3),
                                      due=rng.randint(2, n - 1), tardiness_cost=rng.randint(2, 8),
                                      min_intensity=.25, max_intensity=.75) for _ in range(n)])


def order_cost(p, solution):
    from math import isclose

    load = [0] * len(p.capacities)
    score = 0
    for order, window in zip(p.orders, solution["windows"], strict=True):
        start, intensities = window["start"], window["intensities"]
        assert order["release"] <= start and start + len(intensities) <= len(load)
        assert isclose(sum(intensities), 1, abs_tol=1e-9)
        for t, q in enumerate(intensities, start):
            assert order["min_intensity"] - 1e-9 <= q <= order["max_intensity"] + 1e-9
            load[t] += q * order["work"]
        score += order["tardiness_cost"] * max(0, start + len(intensities) - 1 - order["due"])
    return score + p.overtime_cost * sum(max(0, a - b) for a, b in zip(load, p.capacities))


def order_formulate(p, model):
    from math import ceil, floor

    horizon = len(p.capacities)
    load = [[] for _ in p.capacities]
    choices = []
    for order in p.orders:
        options = []
        lo, hi = order["min_intensity"], order["max_intensity"]
        for start in range(order["release"], horizon):
            for length in range(ceil(1 / hi), min(floor(1 / lo), horizon - start) + 1):
                tardy = order["tardiness_cost"] * max(0, start + length - 1 - order["due"])
                take = model.addBinary(obj=tardy)
                intensity = [model.addVariable(lb=0, ub=hi) for _ in range(length)]
                model.addConstr(sum(intensity) == take)
                for t, var in enumerate(intensity, start):
                    model.addConstr(var >= lo * take)
                    model.addConstr(var <= hi * take)
                    load[t].append(order["work"] * var)
                options.append((take, start, intensity))
        model.addConstr(sum(var for var, _, _ in options) == 1)
        choices.append(options)
    for cap, terms in zip(p.capacities, load):
        overtime = model.addVariable(lb=0, obj=p.overtime_cost)
        model.addConstr(overtime >= sum(terms) - cap)

    def decode(solver):
        return dict(windows=[next(dict(start=start, intensities=[solver.val(v) for v in qs])
                                  for pick, start, qs in options if solver.val(pick) > .5)
                             for options in choices])

    return decode


def order_highs(p, start, seconds):
    from .campaign_energy import optimization

    return optimization(order_formulate, p, start, seconds)


MODELS["order_windows"] = (order_case, order_highs, order_cost, "highs")
