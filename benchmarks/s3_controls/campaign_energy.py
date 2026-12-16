"""Native unit commitment and price-tree controls with HiGHS."""

from dataclasses import asdict
from itertools import product
from math import inf
from random import Random
from time import perf_counter

from scheduling_craft import dispatch, energy


def optimization(formulate, problem, start, seconds):
    import highspy

    model = highspy.Highs()
    model.setOptionValue("output_flag", False)
    model.setOptionValue("threads", 1)
    model.setOptionValue("random_seed", 41)
    model.setOptionValue("mip_rel_gap", 0.0)
    model.setOptionValue("mip_feasibility_tolerance", 1e-9)
    model.setOptionValue("primal_feasibility_tolerance", 1e-9)
    decode = formulate(problem, model)
    last, best = None, inf

    def update(event):
        nonlocal last, best
        value = event.data_out.objective_function_value
        if value < best:
            last = perf_counter() - start
            best = value

    model.cbMipImprovingSolution += update
    model.setOptionValue("time_limit", max(0.0, seconds - (perf_counter() - start)))
    model.run()
    status = model.getModelStatus()
    reasons = {highspy.HighsModelStatus.kOptimal: "proved", highspy.HighsModelStatus.kTimeLimit: "time",
               highspy.HighsModelStatus.kInfeasible: "infeasible"}
    if status not in reasons:
        raise AssertionError(status)
    have = model.getSolution().value_valid
    return dict(solution=decode(model) if have else None,
                objective=model.getObjectiveValue() if have else None,
                status=model.modelStatusToString(status), stop_reason=reasons[status], last_improvement_s=last)


def uc_case(seed):
    rng = Random(seed)
    units = [
        dict(minimum_output=12, maximum_output=58, ramp_up=21, ramp_down=23,
             startup_limit=39, shutdown_limit=41, minimum_up=2, minimum_down=2,
             initial_duration=2, initial_output=32, no_load_cost=rng.randint(60, 120),
             production_cost=[dict(width=30, marginal_cost=rng.randint(10, 14)),
                              dict(width=16, marginal_cost=rng.randint(17, 24))],
             startup_cost=[dict(maximum_downtime=2, cost=rng.randint(100, 150)),
                           dict(maximum_downtime=None, cost=rng.randint(180, 260))]),
        dict(minimum_output=6, maximum_output=36, ramp_up=22, ramp_down=22,
             startup_limit=28, shutdown_limit=29, minimum_up=2, minimum_down=1,
             initial_duration=-3, initial_output=0, no_load_cost=rng.randint(35, 70),
             production_cost=[dict(width=30, marginal_cost=rng.randint(21, 29))],
             startup_cost=[dict(maximum_downtime=None, cost=rng.randint(60, 120))]),
    ]
    demand = [rng.randint(31, 40), rng.randint(54, 62), rng.randint(69, 79),
              rng.randint(54, 62), rng.randint(44, 50)]
    return energy.UnitCommitment(units, demand, [rng.randint(5, 10) for _ in demand])


def uc_cost(p, solution):
    demand = [0] * len(p.demand)
    reserve = [0] * len(p.demand)
    cost = 0
    for g, on, power, capacity in zip(p.generators, solution["online"], solution["output"],
                                      solution["available"], strict=True):
        duration = abs(g["initial_duration"])
        previous = g["initial_duration"] > 0
        last = g["initial_output"]
        for t, (state, mw, avail) in enumerate(zip(on, power, capacity, strict=True)):
            low, high = (g["minimum_output"], g["maximum_output"]) if state else (0, 0)
            assert low - 1e-7 <= mw <= avail + 1e-7 and avail <= high + 1e-7
            if previous != state:
                assert duration >= g["minimum_up" if previous else "minimum_down"]
            if previous and state:
                assert -g["ramp_down"] - 1e-7 <= mw - last <= g["ramp_up"] + 1e-7
            elif state:
                assert mw <= g["startup_limit"] + 1e-7
            elif previous:
                assert last <= g["shutdown_limit"] + 1e-7
            if state:
                cost += g["no_load_cost"]
                leftover = max(0, mw - low)
                for segment in g["production_cost"]:
                    used = min(leftover, segment["width"])
                    cost += used * segment["marginal_cost"]
                    leftover -= used
                if not previous:
                    cost += next(x["cost"] for x in g["startup_cost"]
                                 if x["maximum_downtime"] is None or duration <= x["maximum_downtime"])
            demand[t] += mw
            reserve[t] += avail
            duration = duration + 1 if state == previous else 1
            previous, last = state, mw
    assert all(abs(a - b) < 1e-7 for a, b in zip(p.demand, demand))
    assert all(a + 1e-7 >= b + c for a, b, c in zip(reserve, p.demand, p.reserve))
    return cost


def uc_formulate(p, solver):
    import highspy

    matrix = dispatch._Model()
    horizon = len(p.demand)
    fleet = asdict(p)["generators"]
    units = [dispatch._add_unit(matrix, generator, horizon, None) for generator in fleet]
    for t, (load, reserve) in enumerate(zip(p.demand, p.reserve)):
        matrix.constraint([(output[t], 1) for _, output in units], lower=load, upper=load)
        matrix.constraint([(online[t], generator["maximum_output"])
                           for (online, _), generator in zip(units, fleet)], lower=load + reserve)
    vars_ = [solver.addVariable(lb=a, ub=b, obj=cost,
                                type=highspy.HighsVarType.kInteger if integer else highspy.HighsVarType.kContinuous)
             for a, b, cost, integer in zip(matrix.lower, matrix.upper, matrix.cost, matrix.integer)]
    rows = [highspy.highs.highs_linear_expression() for _ in matrix.row_lower]
    for i, j, value in zip(matrix.row, matrix.column, matrix.value):
        rows[i] += value * vars_[j]
    for term, lo, hi in zip(rows, matrix.row_lower, matrix.row_upper):
        solver.addConstr(lo <= term <= hi)

    def decode(model):
        online = [[model.val(vars_[j]) >= .5 for j in row] for row, _ in units]
        return dict(online=online, output=[[model.val(vars_[j]) if on else 0 for j, on in zip(row, state)]
                                         for (_, row), state in zip(units, online)],
                    available=[[g["maximum_output"] if on else 0 for on in state]
                               for g, state in zip(fleet, online)])

    return decode


def uc_highs(p, start, seconds):
    return optimization(uc_formulate, p, start, seconds)


def commitment_case(seed):
    rng = Random(seed)
    periods = rng.randint(4, 6)
    units = [dict(min_power=10, max_power=60, min_up=2, min_down=2,
                  ramp_up=15, ramp_down=18, startup_ramp=35, shutdown_ramp=24,
                  operating_cost=rng.randint(50, 90), variable_cost=rng.randint(9, 15),
                  startup_costs=[40 + 10 * t for t in range(periods)]),
             dict(min_power=4, max_power=30, min_up=1, min_down=1,
                  ramp_up=12, ramp_down=10, startup_ramp=20, shutdown_ramp=15,
                  operating_cost=rng.randint(40, 50), variable_cost=rng.randint(17, 23),
                  startup_costs=[20 + 4 * t for t in range(periods)])]
    scenarios = [dict(probability=chance, demand=[rng.randint(26, 34), rng.randint(33, maximum),
                                                 *[rng.randint(26, maximum) for _ in range(periods - 2)]],
                      reserve=[rng.randint(5, 9) for _ in range(periods)])
                 for chance, maximum in [(0.65, 46), (0.35, 57)]]
    return energy.CommonCommitment(units, scenarios)


def commitment_fixed(unit, path):
    previous, off, total = False, 0, 0
    starts, stops = [], []
    for t, live in enumerate(path):
        if live:
            total += unit["operating_cost"]
            if not previous:
                total += unit["startup_costs"][off - 1] if off else 0
                starts.append(t)
            off = 0
        else:
            if previous:
                stops.append(t)
            off += 1
        if t + 1 >= unit["min_up"] and sum(s > t - unit["min_up"] for s in starts) > int(live):
            return None
        if t + 1 >= unit["min_down"] and sum(s > t - unit["min_down"] for s in stops) > int(not live):
            return None
        previous = live
    return total


def commitment_cost(p, solution):
    states = solution["on"]
    total = sum(commitment_fixed(unit, path) for unit, path in zip(p.units, states, strict=True))
    for scenario, production, capacities in zip(p.scenarios, solution["production"],
                                                 solution["capacity"], strict=True):
        for i, (unit, row, capacity) in enumerate(zip(p.units, production, capacities, strict=True)):
            previous, last = False, 0
            for live, mw, cap in zip(states[i], row, capacity, strict=True):
                lo, hi = (unit["min_power"], unit["max_power"]) if live else (0, 0)
                assert lo - 1e-7 <= mw <= cap + 1e-7 and cap <= hi + 1e-7
                up = unit["ramp_up"] if previous else unit["startup_ramp"] if live else 0
                down = unit["ramp_down"] if live else unit["shutdown_ramp"] if previous else 0
                assert -down - 1e-7 <= mw - last <= up + 1e-7
                total += scenario["probability"] * unit["variable_cost"] * mw
                previous, last = live, mw
        for t, (load, reserve) in enumerate(zip(scenario["demand"], scenario["reserve"])):
            assert sum(row[t] for row in production) >= load - 1e-7
            assert sum(row[t] for row in capacities) >= load + reserve - 1e-7
    return total


def commitment_formulate(p, model):
    horizon = len(p.scenarios[0]["demand"])
    states = []
    for unit in p.units:
        paths = []
        for path in product([False, True], repeat=horizon):
            cost = commitment_fixed(unit, path)
            if cost is not None:
                paths.append((model.addBinary(obj=cost), path))
        model.addConstr(sum(var for var, _ in paths) == 1)
        states.append(paths)
    production = []
    for scenario in p.scenarios:
        rows = []
        for unit, paths in zip(p.units, states):
            power = []
            for t in range(horizon):
                on = sum(v for v, path in paths if path[t])
                prior = sum(v for v, path in paths if t and path[t - 1])
                starts = sum(v for v, path in paths if path[t] and (not t or not path[t - 1]))
                stops = sum(v for v, path in paths if t and path[t - 1] and not path[t])
                mw = model.addVariable(lb=0, ub=unit["max_power"], obj=unit["variable_cost"] * scenario["probability"])
                model.addConstr(mw >= unit["min_power"] * on)
                model.addConstr(mw <= unit["max_power"] * on)
                prev = power[-1] if power else 0
                model.addConstr(mw - prev <= unit["ramp_up"] * prior + unit["startup_ramp"] * starts)
                model.addConstr(prev - mw <= unit["ramp_down"] * on + unit["shutdown_ramp"] * stops)
                power.append(mw)
            rows.append(power)
        production.append(rows)
        for t, (demand, reserve) in enumerate(zip(scenario["demand"], scenario["reserve"])):
            model.addConstr(sum(row[t] for row in rows) >= demand)
            model.addConstr(sum(unit["max_power"] * var for unit, paths in zip(p.units, states)
                                for var, path in paths if path[t]) >= demand + reserve)

    def decode(solver):
        on = [next(list(path) for var, path in paths if solver.val(var) >= .5) for paths in states]
        return dict(on=on, production=[[[solver.val(v) for v in powers] for powers in rows] for rows in production],
                    capacity=[[[unit["max_power"] if live else 0 for live in path]
                               for unit, path in zip(p.units, on)] for _ in p.scenarios])

    return decode


def commitment_highs(p, start, seconds):
    return optimization(commitment_formulate, p, start, seconds)


def tree_case(seed):
    rng = Random(seed)
    nodes = [dict(parent=None, probability=1.0, price=rng.randint(8, 25))]
    for i in range(rng.randint(3, 4)):
        parents = [0] if i == 0 else list(range(2 ** i - 1, 2 ** (i + 1) - 1))
        for parent in parents:
            share = rng.choice([0.25, 0.5, 0.75])
            for fraction in (share, 1 - share):
                nodes.append(dict(parent=parent, probability=fraction * nodes[parent]["probability"],
                                  price=rng.randint(4, 40)))
    return energy.TreeProfit(nodes, 12, 43, rng.randint(8, 13), rng.randint(7, 12), 2, 2,
                             rng.randint(25, 50), 12, rng.randint(32, 58), 11,
                             [dict(slope=14, intercept=-90)])


def tree_cost(p, solution):
    def series(name):
        default = solution["defaults"][name]
        return [solution[name].get(str(i), solution[name].get(i, default)) for i in range(len(p.nodes))]

    on, power, starts = series("on"), series("power"), series("startup")
    lock = [0] * len(p.nodes)
    total = 0
    for i, node in enumerate(p.nodes):
        live, mw = on[i], power[i]
        lo, hi = (p.min_power, p.max_power) if live else (0, 0)
        assert lo - 1e-7 <= mw <= hi + 1e-7
        fuel = max([p.variable_cost * mw, *[s["slope"] * mw + s["intercept"] for s in p.fuel_segments]])
        value = node["price"] * mw - fuel - p.operating_cost if live else 0
        j = node["parent"]
        if j is not None:
            assert bool(starts[i]) == bool(live and not on[j])
            if live == on[j]:
                lock[i] = max(0, lock[j] - 1)
                if live:
                    assert -p.ramp_down - 1e-7 <= mw - power[j] <= p.ramp_up + 1e-7
            else:
                assert lock[j] == 0
                lock[i] = (p.min_up if live else p.min_down) - 1
                value -= p.startup_cost if live else p.shutdown_cost
        total += node["probability"] * value
    return total


def tree_formulate(p, model):
    # HiGHS minimizes negative profit. Reporting flips the native objective.
    on, power, startups, shutdowns = [], [], [], []
    for i, node in enumerate(p.nodes):
        prob = node["probability"]
        on.append(model.addBinary(obj=prob * p.operating_cost))
        power.append(model.addVariable(lb=0, ub=p.max_power, obj=-prob * node["price"]))
        fuel = model.addVariable(lb=0, obj=prob)
        model.addConstr(power[i] <= p.max_power * on[i])
        model.addConstr(power[i] >= p.min_power * on[i])
        model.addConstr(fuel >= p.variable_cost * power[i])
        for segment in p.fuel_segments:
            model.addConstr(fuel >= segment["slope"] * power[i] + segment["intercept"] * on[i])
        j = node["parent"]
        if j is None:
            startups.append(None)
            shutdowns.append(None)
            continue
        up = model.addBinary(obj=prob * p.startup_cost)
        down = model.addBinary(obj=prob * p.shutdown_cost)
        startups.append(up)
        shutdowns.append(down)
        model.addConstr(on[i] - on[j] == up - down)
        model.addConstr(up + down <= 1)
        model.addConstr(power[i] - power[j] <= p.ramp_up + p.max_power * up)
        model.addConstr(power[j] - power[i] <= p.ramp_down + p.max_power * down)
        parent = j
        for distance in range(1, max(p.min_up, p.min_down)):
            if parent is None or parent == 0:
                break
            if distance < p.min_up:
                model.addConstr(on[i] >= startups[parent])
            if distance < p.min_down:
                model.addConstr(on[i] <= 1 - shutdowns[parent])
            parent = p.nodes[parent]["parent"]

    def decode(solver):
        return dict(on={i: solver.val(v) > .5 for i, v in enumerate(on)},
                    power={i: solver.val(v) for i, v in enumerate(power)},
                    startup={i: solver.val(v) > .5 for i, v in enumerate(startups) if i},
                    defaults=dict(on=False, power=0, startup=False))

    return decode


def tree_highs(p, start, seconds):
    row = optimization(tree_formulate, p, start, seconds)
    if row["objective"] is not None:
        row["objective"] *= -1
    return row


MODELS = {
    "unit_commitment": (uc_case, uc_highs, uc_cost, "highs"),
    "common_commitment": (commitment_case, commitment_highs, commitment_cost, "highs"),
    "tree_profit": (tree_case, tree_highs, tree_cost, "highs", "matched", True),
}
