"""HiGHS controls for sparse linear certificates."""

from math import inf
from random import Random
from time import perf_counter


from scheduling_craft.scenario import RobustAppointments


def appointment_case(seed):
    rng = Random(seed)
    n = rng.randint(3, 6)
    horizon = n * 5
    assignments = [list(range(i * n, (i + 1) * n)) for i in range(n)]
    times = list(range(n * n, n * n + n))
    lower = [0] * (n * n + n)
    upper = [1] * (n * n) + [horizon] * n
    objective = [0] * len(lower)
    row_offsets, columns, coefficients, row_lower = [0], [], [], []
    targets = [(rng.randint(0, horizon - 3), rng.randint(2, horizon)) for _ in range(n)]
    for patient in range(n):
        regret = [len(lower), len(lower) + 1]
        lower.extend([0, 0])
        upper.extend([None, None])
        objective.extend([rng.choice([0.25, 0.5, 0.75]), 0])
        objective[-1] = 1 - objective[-2]
        for position in range(n):
            for scenario, cost in enumerate(regret):
                target = targets[patient][scenario]
                for sign in (-1, 1):
                    columns.extend([cost, times[position], assignments[patient][position]])
                    coefficients.extend([1, sign, -horizon])
                    row_offsets.append(len(columns))
                    row_lower.append(sign * target - horizon)
    order = list(range(n))
    rng.shuffle(order)
    return RobustAppointments(
        horizon=horizon, assignment_columns=assignments, time_columns=times,
        variable_lower=lower, variable_upper=upper, integer_columns=list(range(n * n)),
        objective=objective, objective_offset=0, row_offsets=row_offsets, columns=columns,
        coefficients=coefficients, row_lower=row_lower, row_upper=[None] * len(row_lower),
        initial_order=order,
    )


def sparse_rows(p):
    for a, b, lo, hi in zip(p.row_offsets[:-1], p.row_offsets[1:], p.row_lower, p.row_upper, strict=True):
        yield p.columns[a:b], p.coefficients[a:b], lo, hi


def appointment_cost(p, solution):
    order, times, values = (solution[k] for k in ("sequence", "schedule", "values"))
    assert sorted(order) == list(range(len(p.time_columns)))
    assert abs(times[0]) < 1e-6
    assert all(a <= b + 1e-6 for a, b in zip(times, times[1:]))
    for position, patient in enumerate(order):
        assert abs(times[position] - values[p.time_columns[position]]) < 1e-6
        for i, row in enumerate(p.assignment_columns):
            assert abs(values[row[position]] - (i == patient)) < 1e-6
    for value, lo, hi in zip(values, p.variable_lower, p.variable_upper, strict=True):
        assert lo is None or value >= lo - 1e-6
        assert hi is None or value <= hi + 1e-6
    for j in p.integer_columns:
        assert abs(values[j] - round(values[j])) < 1e-6
    for cols, coeff, lo, hi in sparse_rows(p):
        value = sum(values[j] * a for j, a in zip(cols, coeff, strict=True))
        assert lo is None or value >= lo - 1e-6
        assert hi is None or value <= hi + 1e-6
    return p.objective_offset + sum(a * b for a, b in zip(p.objective, values, strict=True))


def appointment_highs(p, start, seconds):
    import highspy
    import numpy as np
    solver = highspy.Highs()
    solver.setOptionValue("output_flag", False)
    solver.setOptionValue("threads", 1)
    solver.setOptionValue("random_seed", 41)
    solver.setOptionValue("mip_rel_gap", 0.0)
    n = len(p.objective)
    bounds = lambda seq, fallback: np.array([fallback if v is None else v for v in seq])
    solver.addVars(n, bounds(p.variable_lower, -inf), bounds(p.variable_upper, inf))
    solver.changeColsCost(n, np.arange(n, dtype=np.int32), np.array(p.objective, dtype=float))
    solver.changeObjectiveOffset(p.objective_offset)
    for j in p.integer_columns:
        solver.changeColIntegrality(j, highspy.HighsVarType.kInteger)

    def row(cols, coeff, lo, hi):
        solver.addRow(-inf if lo is None else lo, inf if hi is None else hi, len(cols),
                      np.array(cols, dtype=np.int32), np.array(coeff, dtype=float))

    for cols in [*p.assignment_columns, *zip(*p.assignment_columns)]:
        row(cols, [1] * len(cols), 1, 1)
    row([p.time_columns[0]], [1], 0, 0)
    for a, b in zip(p.time_columns, p.time_columns[1:]):
        row([a, b], [1, -1], None, 0)
    for fields in sparse_rows(p):
        row(*fields)

    last = None
    best = inf

    def improvement(event):
        nonlocal last, best
        objective = event.data_out.objective_function_value
        if objective < best:
            best = objective
            last = perf_counter() - start

    solver.cbMipImprovingSolution += improvement
    solver.setOptionValue("time_limit", max(0.0, seconds - (perf_counter() - start)))
    solver.run()
    status = solver.getModelStatus()
    raw = solver.getSolution()
    solution = claim = None
    if raw.value_valid:
        values = list(raw.col_value)
        order = [max(range(len(p.time_columns)), key=lambda i: values[p.assignment_columns[i][j]])
                 for j in range(len(p.time_columns))]
        solution = dict(sequence=order, schedule=[values[j] for j in p.time_columns], values=values)
        claim = solver.getObjectiveValue()
    stop = {highspy.HighsModelStatus.kOptimal: "proved",
            highspy.HighsModelStatus.kTimeLimit: "time",
            highspy.HighsModelStatus.kInfeasible: "infeasible"}.get(status)
    if stop is None:
        raise AssertionError(("unexpected HiGHS status", status))
    return dict(solution=solution, objective=claim, status=solver.modelStatusToString(status),
                stop_reason=stop, last_improvement_s=last)


MODELS = {
    "robust_appointments": (appointment_case, appointment_highs, appointment_cost, "highs"),
}


def lot_case(seed):
    from scheduling_craft.project import LotSizing

    rng = Random(seed)
    periods = rng.choice([3, 4])
    demands = [[rng.randint(1, 4) / 4 for _ in range(periods)] for _ in range(2)]
    machine = dict(
        periods=[dict(capacity=rng.randint(14, 20) / 4, processing_times=[1, 1.25],
                      setup_limits=[1, 1]) for _ in range(periods)],
        setup_times=[[0, rng.randint(1, 2) / 4], [rng.randint(1, 3) / 4, 0]],
        setup_costs=[[0, rng.randint(2, 5)], [rng.randint(1, 4), 0]],
    )
    return LotSizing(demands, [rng.randint(2, 5), rng.randint(2, 5)], [0.25, 0.25],
                     [[2] * periods for _ in range(2)], [machine])


def lot_cost(p, solution):
    horizon = len(p.demands[0])
    inventory = [0, 0]
    produced = [[0, 0] for _ in range(horizon)]
    objective = 0
    for machine, witness in zip(p.machines, solution["machines"], strict=True):
        state = witness["initial_item"]
        run_quantity = required = 0
        for t, (period, lots) in enumerate(zip(machine["periods"], witness["periods"], strict=True)):
            counts = [int(state == i) for i in range(2)]
            elapsed = 0
            for lot in lots:
                item, quantity = lot["item"], lot["quantity"]
                assert quantity >= 0
                if item != state:
                    assert run_quantity >= required - 1e-7
                    counts[item] += 1
                    elapsed += machine["setup_times"][state][item]
                    objective += machine["setup_costs"][state][item]
                    state, run_quantity, required = item, 0, p.minimum_lots[item]
                elapsed += quantity * period["processing_times"][item]
                run_quantity += quantity
                produced[t][item] += quantity
            assert elapsed <= period["capacity"] + 1e-7
            assert all(a <= b for a, b in zip(counts, period["setup_limits"]))
        assert run_quantity >= required - 1e-7
    for t in range(horizon):
        for i in range(2):
            assert produced[t][i] <= p.production_limits[i][t] + 1e-7
            inventory[i] += produced[t][i] - p.demands[i][t]
            assert inventory[i] >= -1e-7
            objective += max(0, inventory[i]) * p.holding_costs[i]
    assert all(abs(x) < 1e-7 for x in inventory)
    return objective


def lot_highs(p, start, seconds):
    from itertools import product
    import highspy

    # With two items and one allowed opening/setup per item, any period
    # either keeps the setup or switches once. Each path fixes the setup
    # times/cost and all same-item run boundaries, leaving continuous LPs.
    machine, = p.machines
    horizon = len(machine["periods"])
    best = inf
    solution = last = None
    stop = "proved"
    for initial, *closing in product(range(2), repeat=horizon + 1):
        remaining = seconds - (perf_counter() - start)
        if remaining <= 0:
            stop = "time"
            break
        model = highspy.Highs()
        model.setOptionValue("output_flag", False)
        model.setOptionValue("threads", 1)
        qty = {}
        state = initial
        previous_runs = []
        run = []
        require_minimum = False
        setup_cost = 0
        for t, final in enumerate(closing):
            period = machine["periods"][t]
            qty[t, state] = model.addVariable(lb=0, ub=p.production_limits[state][t])
            run.append(qty[t, state])
            if final != state:
                if require_minimum:
                    previous_runs.append((state, run))
                qty[t, final] = model.addVariable(lb=0, ub=p.production_limits[final][t])
                run = [qty[t, final]]
                require_minimum = True
            setup = machine["setup_times"][state][final]
            setup_cost += machine["setup_costs"][state][final]
            model.addConstr(sum(var * period["processing_times"][i] for (time, i), var in qty.items()
                                if time == t) <= period["capacity"] - setup)
            state = final
        if require_minimum:
            previous_runs.append((state, run))
        for i, variables in previous_runs:
            model.addConstr(sum(variables) >= p.minimum_lots[i])
        cost = 0
        for i in range(2):
            for t in range(horizon):
                produced = highspy.highs.highs_linear_expression()
                for u in range(t + 1):
                    if (u, i) in qty:
                        produced += qty[u, i]
                demand = sum(p.demands[i][:t + 1])
                if t + 1 == horizon:
                    model.addConstr(produced == demand)
                else:
                    model.addConstr(produced >= demand)
                    cost += p.holding_costs[i] * (produced - demand)
        model.setOptionValue("time_limit", max(0.0, seconds - (perf_counter() - start)))
        model.minimize(cost + setup_cost)
        status = model.getModelStatus()
        if status == highspy.HighsModelStatus.kTimeLimit:
            stop = "time"
            break
        if status == highspy.HighsModelStatus.kInfeasible:
            continue
        if status != highspy.HighsModelStatus.kOptimal:
            raise AssertionError(status)
        value = model.getObjectiveValue()
        if value < best:
            best = value
            last = perf_counter() - start
            state = initial
            periods = []
            for t, final in enumerate(closing):
                items = [state] if state == final else [state, final]
                periods.append([dict(item=i, quantity=model.val(qty[t, i])) for i in items])
                state = final
            solution = dict(machines=[dict(initial_item=initial, periods=periods)])
    return dict(solution=solution, objective=best if solution else None, status=stop,
                stop_reason=stop, last_improvement_s=last)


MODELS["lot_sizing"] = (lot_case, lot_highs, lot_cost, "highs")
