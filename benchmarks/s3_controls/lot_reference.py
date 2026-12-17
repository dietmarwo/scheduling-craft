"""Independent lot-sizing witness checker and continuous HiGHS controls."""
from collections import Counter
from itertools import product
from math import isfinite
from time import monotonic

EPS = 1e-7


def _require(condition, reason):
    if not condition:
        raise ValueError(reason)


def _number(value):
    return type(value) in (int, float) and isfinite(value) and value >= 0


def _dimensions(problem):
    demands = problem["demands"]
    _require(bool(demands) and bool(demands[0]) and bool(problem["machines"]),
             "empty problem dimension")
    n, horizon = len(demands), len(demands[0])

    def vector(values, size):
        return len(values) == size and all(map(_number, values))

    def matrix(values, rows, columns):
        return len(values) == rows and all(vector(row, columns) for row in values)

    for values in (demands, problem["production_limits"]):
        _require(matrix(values, n, horizon), "item-period dimensions or values")
    for key in ("holding_costs", "minimum_lots"):
        _require(vector(problem[key], n), "item dimensions or values")
    for machine in problem["machines"]:
        for key in ("setup_times", "setup_costs"):
            _require(matrix(machine[key], n, n), "setup dimensions or values")
        _require(len(machine["periods"]) == horizon, "machine horizon")
        for period in machine["periods"]:
            limits = period["setup_limits"]
            _require(len(limits) == n and all(type(x) is int and x >= 0 for x in limits),
                     "setup limit dimensions or values")
            _require(_number(period["capacity"]) and vector(period["processing_times"], n),
                     "capacity or processing data")
    return n, horizon


def check(problem, plan, tolerance=EPS):
    """Return reconstructed cost or raise ValueError for an invalid witness."""
    demands = problem["demands"]
    n, horizon = _dimensions(problem)
    produced = [[0.0] * horizon for _ in demands]
    cost = 0.0
    _require(len(plan["machines"]) == len(problem["machines"]), "machine count")
    for machine, schedule in zip(problem["machines"], plan["machines"]):
        item = schedule["initial_item"]
        _require(type(item) is int and 0 <= item < n, "initial item")
        _require(len(schedule["periods"]) == horizon, "period count")
        run, minimum = 0.0, 0.0
        for t, (period, lots) in enumerate(zip(machine["periods"], schedule["periods"])):
            counts = Counter({item: 1})
            elapsed = 0.0
            for lot in lots:
                nxt, quantity = lot["item"], lot["quantity"]
                _require(type(nxt) is int and 0 <= nxt < n, "lot item")
                _require(_number(quantity), "lot quantity")
                if nxt != item:
                    _require(run + tolerance >= minimum, "minimum run before switch")
                    counts[nxt] += 1
                    elapsed += machine["setup_times"][item][nxt]
                    cost += machine["setup_costs"][item][nxt]
                    item, run, minimum = nxt, 0.0, problem["minimum_lots"][nxt]
                elapsed += quantity * period["processing_times"][item]
                run += quantity
                produced[item][t] += quantity
            _require(all(count <= period["setup_limits"][i] for i, count in counts.items()),
                     "opening or setup count")
            _require(elapsed <= period["capacity"] + tolerance, "machine capacity")
        _require(run + tolerance >= minimum, "final minimum run")
    for i in range(n):
        stock = 0.0
        for t in range(horizon):
            _require(produced[i][t] <= problem["production_limits"][i][t] + tolerance,
                     "shared production limit")
            stock += produced[i][t] - demands[i][t]
            _require(stock >= -tolerance, "negative stock")
            cost += max(0, stock) * problem["holding_costs"][i]
        _require(stock <= tolerance, "terminal stock")
    _require(isfinite(cost), "nonfinite objective")
    return cost


def _highs():
    import highspy

    model = highspy.Highs()
    for key, value in (("output_flag", False), ("threads", 1),
                       ("primal_feasibility_tolerance", 1e-9),
                       ("mip_feasibility_tolerance", 1e-8),
                       ("mip_rel_gap", 0.0), ("mip_abs_gap", 0.0)):
        model.setOptionValue(key, value)
    return model, highspy


def _stock(model, problem, production, expression):
    cost = 0
    for i, demands in enumerate(problem["demands"]):
        previous = 0
        for t, demand in enumerate(demands):
            amount = sum(production[i][t], expression())
            stock = model.addVariable(ub=0 if t + 1 == len(demands) else float("inf"))
            model.addConstr(amount <= problem["production_limits"][i][t])
            model.addConstr(stock == previous + amount - demand)
            cost += stock * problem["holding_costs"][i]
            previous = stock
    return cost


def _paths(machine, n, deadline):
    def extend(t, item, prefix):
        if monotonic() >= deadline:
            raise TimeoutError
        if t == len(machine["periods"]):
            yield prefix
            return
        period = machine["periods"][t]
        counts = Counter({item: 1})
        if not period["setup_limits"][item]:
            return

        def visits(sequence, elapsed):
            yield from extend(t + 1, sequence[-1], prefix + (sequence,))
            previous = sequence[-1]
            for nxt in range(n):
                if nxt == previous or counts[nxt] >= period["setup_limits"][nxt]:
                    continue
                use = elapsed + machine["setup_times"][previous][nxt]
                if use <= period["capacity"]:
                    counts[nxt] += 1
                    yield from visits(sequence + (nxt,), use)
                    counts[nxt] -= 1

        yield from visits((item,), 0)

    for item in range(n):
        yield from extend(0, item, ())


def _joint_lp(problem, paths, deadline):
    model, highspy = _highs()
    n, horizon = len(problem["demands"]), len(problem["demands"][0])
    production = [[[] for _ in range(horizon)] for _ in range(n)]
    variables = []
    cost = 0
    for machine, path in zip(problem["machines"], paths):
        periods = []
        state = path[0][0]
        run = 0
        minimum = 0
        for t, sequence in enumerate(path):
            period = machine["periods"][t]
            capacity = period["capacity"]
            used = highspy.highs.highs_linear_expression()
            visits = []
            for item in sequence:
                if item != state:
                    if minimum:
                        model.addConstr(run >= minimum)
                    capacity -= machine["setup_times"][state][item]
                    cost += machine["setup_costs"][state][item]
                    state, run, minimum = item, 0, problem["minimum_lots"][item]
                qty = model.addVariable()
                run += qty
                visits.append((item, qty))
                production[item][t].append(qty)
                used += qty * period["processing_times"][item]
            model.addConstr(used <= capacity)
            periods.append(visits)
        if minimum:
            model.addConstr(run >= minimum)
        variables.append(periods)
    cost += _stock(model, problem, production, highspy.highs.highs_linear_expression)
    model.setOptionValue("time_limit", max(0, deadline - monotonic()))
    model.minimize(cost)
    status = model.getModelStatus()
    if status == highspy.HighsModelStatus.kInfeasible:
        return None
    if status == highspy.HighsModelStatus.kTimeLimit:
        raise TimeoutError
    _require(status == highspy.HighsModelStatus.kOptimal, f"joint LP status {status}")
    return dict(machines=[
        dict(initial_item=path[0][0], periods=[
            [dict(item=item, quantity=max(0, model.val(qty))) for item, qty in visits]
            for visits in periods])
        for path, periods in zip(paths, variables)])


def tiny_oracle(problem, time_limit=60, combination_limit=100_000):
    """Exhaust setup paths and optimize quantities jointly for each combination."""
    deadline = monotonic() + time_limit
    best, solution, evaluated = float("inf"), None, 0
    status = "proved"
    try:
        paths = []
        for machine in problem["machines"]:
            options = []
            for path in _paths(machine, len(problem["demands"]), deadline):
                if len(options) >= combination_limit:
                    raise OverflowError
                options.append(path)
            paths.append(options)
        for combination in product(*paths):
            if evaluated >= combination_limit:
                raise OverflowError
            if monotonic() >= deadline:
                raise TimeoutError
            candidate = _joint_lp(problem, combination, deadline)
            evaluated += 1
            if candidate is not None:
                value = check(problem, candidate)
                if value < best:
                    best, solution = value, candidate
    except TimeoutError:
        status = "time"
    except OverflowError:
        status = "combination_limit"
    if status == "proved" and solution is None:
        status = "infeasible"
    return dict(status=status, objective=best if solution is not None else None,
                lower_bound=best if status == "proved" else None,
                solution=solution, combinations=evaluated)


def solve_reference(problem, time_limit=60, planted=None):
    """Solve a complete visit-slot MILP and independently check the incumbent.

    Each slot has one item. A same-item arc can pad a period and can move
    continuous quantity without adding a setup. A transition to a new item
    consumes that item's visit allowance. Period-opening slots continue the
    previous state and consume one visit even when the period is idle.
    """
    return _slot_model(problem, time_limit, planted, None)


def construct_start(problem, time_limit, max_slots=2):
    """Seek one checked witness. A restricted solve cannot certify cost or infeasibility."""
    _require(type(max_slots) is int and max_slots > 0, "positive slot count")
    return _slot_model(problem, time_limit, None, max_slots)


def _slot_model(problem, time_limit, planted, max_slots):
    start = monotonic()
    model, highspy = _highs()
    n, horizon = len(problem["demands"]), len(problem["demands"][0])
    production = [[[] for _ in range(horizon)] for _ in range(n)]
    total_demand = [sum(row) for row in problem["demands"]]
    minimums = problem["minimum_lots"]
    all_slots = []
    cost = 0
    for machine in problem["machines"]:
        previous = credit = None
        machine_slots = []
        for t, period in enumerate(machine["periods"]):
            limits = period["setup_limits"]
            slots = []
            elapsed = highspy.highs.highs_linear_expression()
            visits = [[] for _ in range(n)]
            width = max(1, sum(limits))
            for s in range(width if max_slots is None else min(width, max_slots)):
                state = [model.addBinary() for _ in range(n)]
                model.addConstr(sum(state) == 1)
                amounts = []
                next_credit = []
                arcs = None
                if s:
                    arcs = [[model.addVariable(ub=1) for _ in range(n)] for _ in range(n)]
                    # Binary endpoints force their unique nonzero arc to one.
                    for i in range(n):
                        model.addConstr(sum(arcs[i]) == previous[i])
                        model.addConstr(sum(row[i] for row in arcs) == state[i])
                for i in range(n):
                    upper = min(total_demand[i], problem["production_limits"][i][t])
                    rate = period["processing_times"][i]
                    if rate:
                        upper = min(upper, period["capacity"] / rate)
                    qty = model.addVariable(ub=upper)
                    model.addConstr(qty <= upper * state[i])
                    production[i][t].append(qty)
                    amounts.append(qty)
                    elapsed += qty * rate
                    minimum = minimums[i]
                    earned = model.addVariable(ub=minimum)
                    model.addConstr(earned <= minimum * state[i])
                    next_credit.append(earned)
                    if s == 0:
                        visits[i].append(state[i])
                        if previous is not None:
                            model.addConstr(state[i] == previous[i])
                            model.addConstr(earned <= credit[i] + qty)
                        # At the horizon opening, arbitrary initial credit is allowed.
                    else:
                        incoming = [arcs[j][i] for j in range(n) if j != i]
                        outgoing = sum(arcs[i][j] for j in range(n) if j != i)
                        visits[i].extend(incoming)
                        model.addConstr(credit[i] >= minimum * outgoing)
                        model.addConstr(earned <= credit[i] + qty)
                        model.addConstr(earned <= minimum * arcs[i][i] + qty)
                        for j in range(n):
                            if j != i:
                                elapsed += arcs[j][i] * machine["setup_times"][j][i]
                                cost += arcs[j][i] * machine["setup_costs"][j][i]
                slots.append((state, amounts))
                previous, credit = state, next_credit
            model.addConstr(elapsed <= period["capacity"])
            for i in range(n):
                model.addConstr(sum(visits[i]) <= limits[i])
            machine_slots.append(slots)
        for i in range(n):
            model.addConstr(credit[i] >= minimums[i] * previous[i])
        all_slots.append(machine_slots)
    cost += _stock(model, problem, production, highspy.highs.highs_linear_expression)

    incumbent = None
    objective = None
    if planted is not None:
        objective, incumbent = check(problem, planted), planted
        indices, values = [], []
        for machine_slots, schedule in zip(all_slots, planted["machines"]):
            item = schedule["initial_item"]
            for slots, lots in zip(machine_slots, schedule["periods"]):
                groups = [(item, 0.0)]
                for lot in lots:
                    nxt, quantity = lot["item"], lot["quantity"]
                    if nxt == item:
                        groups[-1] = (item, groups[-1][1] + quantity)
                    else:
                        item = nxt
                        groups.append((item, quantity))
                groups += [(item, 0.0)] * (len(slots) - len(groups))
                for (state, amounts), (i, quantity) in zip(slots, groups, strict=True):
                    indices.extend(var.index for var in state + amounts)
                    values.extend([float(i == j) for j in range(n)])
                    values.extend([quantity if i == j else 0.0 for j in range(n)])
        import numpy as np

        model.setSolution(len(indices), np.asarray(indices, dtype=np.int32),
                          np.asarray(values, dtype=np.float64))

    model.setOptionValue("time_limit", max(0, time_limit - (monotonic() - start)))
    model.minimize(cost if max_slots is None else 0.0 * cost)
    raw_status = model.getModelStatus()
    info = model.getInfo()
    rejected_incumbent = None
    if model.getSolution().value_valid:
        candidate = dict(machines=[])
        for machine_slots in all_slots:
            periods = []
            for slots in machine_slots:
                lots = []
                for state, amounts in slots:
                    item = max(range(n), key=lambda i: model.val(state[i]))
                    lots.append(dict(item=item, quantity=max(0, model.val(amounts[item]))))
                periods.append(lots)
            candidate["machines"].append(dict(initial_item=periods[0][0]["item"],
                                               periods=periods))
        try:
            value = check(problem, candidate)
            if max_slots is None:
                _require(abs(value - info.objective_function_value) <= EPS * max(1, abs(value)),
                         "solver and checker objective mismatch")
            if objective is None or value < objective:
                objective, incumbent = value, candidate
        except ValueError as error:
            rejected_incumbent = str(error)
    if max_slots is not None:
        return dict(status="witness" if incumbent is not None else "unresolved",
                    objective=objective, solution=incumbent, max_slots=max_slots,
                    lower_bound=None, absolute_gap=None, rejected_incumbent=rejected_incumbent,
                    elapsed_s=monotonic() - start)
    bound = max(0.0, info.mip_dual_bound) if isfinite(info.mip_dual_bound) else 0.0
    if objective is not None and bound > objective + EPS * max(1, abs(objective)):
        status = "inconsistent_bound"
        bound = 0.0
    elif raw_status == highspy.HighsModelStatus.kOptimal and objective is not None and not rejected_incumbent:
        status = "proved"
    elif raw_status == highspy.HighsModelStatus.kInfeasible:
        status = "infeasible" if incumbent is None else "inconsistent_infeasibility"
    elif raw_status == highspy.HighsModelStatus.kTimeLimit:
        status = "time"
    else:
        status = "unresolved"
    gap = None if objective is None else max(0.0, objective - bound)
    return dict(status=status, solver_status=str(raw_status), objective=objective,
                lower_bound=bound, absolute_gap=gap, solution=incumbent,
                rejected_incumbent=rejected_incumbent, elapsed_s=monotonic() - start)
