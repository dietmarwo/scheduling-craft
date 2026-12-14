"""Optional sparse unit commitment and dispatch through SciPy's HiGHS solver."""

from __future__ import annotations

from math import inf, isfinite
from time import perf_counter


class _Model:
    def __init__(self):
        self.cost = []
        self.lower = []
        self.upper = []
        self.integer = []
        self.row = []
        self.column = []
        self.value = []
        self.row_lower = []
        self.row_upper = []

    def variable(self, cost=0.0, lower=0.0, upper=1.0, integer=0):
        index = len(self.cost)
        self.cost.append(cost)
        self.lower.append(lower)
        self.upper.append(upper)
        self.integer.append(integer)
        return index

    def constraint(self, terms, lower=-inf, upper=inf):
        row = len(self.row_lower)
        for column, value in terms:
            if value:
                self.row.append(row)
                self.column.append(column)
                self.value.append(value)
        self.row_lower.append(lower)
        self.row_upper.append(upper)


def _add_startup_cost(model, generator, t, online, start):
    tiers = generator["startup_cost"]
    if not tiers:
        return
    model.cost[start] = tiers[0]["cost"]
    initially_on = generator["initial_duration"] > 0
    for previous, tier in zip(tiers, tiers[1:]):
        delta = tier["cost"] - previous["cost"]
        if delta == 0.0:
            continue
        lookback = t - previous["maximum_downtime"] - 1
        if lookback < 0 and (initially_on or lookback < generator["initial_duration"]):
            continue
        recent = online[max(lookback, 0):t]
        if not recent:
            model.cost[start] += delta
            continue
        cold = model.variable(cost=delta)
        model.constraint([(cold, 1), (start, -1)], upper=0)
        model.constraint([(cold, 1), (start, -1), *((u, 1) for u in recent)], lower=0)
        if delta < 0:
            for u in recent:
                model.constraint([(cold, 1), (u, 1)], upper=1)


def _add_unit(model, g, horizon, fixed):
    pmin, pmax = g["minimum_output"], g["maximum_output"]
    initially_on = g["initial_duration"] > 0
    minimum_time = g["minimum_up"] if initially_on else g["minimum_down"]
    obligation = max(minimum_time - abs(g["initial_duration"]), 0)
    online, output, start, stop = [], [], [], []
    for t in range(horizon):
        if fixed is not None:
            state = int(fixed[t])
            u = model.variable(lower=state, upper=state)
        elif t < obligation:
            state = int(initially_on)
            u = model.variable(g["no_load_cost"], lower=state, upper=state)
        else:
            u = model.variable(g["no_load_cost"], integer=1)
        power = model.variable(upper=pmax)
        online.append(u)
        output.append(power)
        if fixed is None:
            start.append(model.variable())
            stop.append(model.variable())

    for t, (u, power) in enumerate(zip(online, output)):
        production = [(power, 1), (u, -pmin)]
        for segment in g["production_cost"]:
            width = segment["width"]
            quantity = model.variable(segment["marginal_cost"], upper=width)
            production.append((quantity, -1))
            model.constraint([(quantity, 1), (u, -width)], upper=0)
        model.constraint(production, lower=0, upper=0)
        model.constraint([(power, 1), (u, -pmax)], upper=0)

        if fixed is not None:
            prior = fixed[t - 1] if t else initially_on
            active = fixed[t]
            if prior and active:
                if t:
                    difference = [(power, 1), (output[t - 1], -1)]
                    model.constraint(difference, -g["ramp_down"], g["ramp_up"])
                else:
                    model.lower[power] = max(0.0, g["initial_output"] - g["ramp_down"])
                    model.upper[power] = min(pmax, g["initial_output"] + g["ramp_up"])
            elif active:
                model.upper[power] = min(pmax, g["startup_limit"])
            elif prior and t:
                model.upper[output[t - 1]] = min(model.upper[output[t - 1]], g["shutdown_limit"])
            continue

        on, off = start[t], stop[t]
        transition = [(u, 1), (on, -1), (off, 1)]
        up = [(power, 1), (on, -g["startup_limit"])]
        down = [(power, -1), (u, -g["ramp_down"]), (off, -g["shutdown_limit"])]
        if t:
            transition.append((online[t - 1], -1))
            up.extend([(output[t - 1], -1), (online[t - 1], -g["ramp_up"])])
            down.append((output[t - 1], 1))
            model.constraint(transition, lower=0, upper=0)
            model.constraint(up, upper=0)
            model.constraint(down, upper=0)
        else:
            model.constraint(transition, lower=int(initially_on), upper=int(initially_on))
            model.constraint(up, upper=g["initial_output"] + int(initially_on) * g["ramp_up"])
            model.constraint(down, upper=-g["initial_output"])
        model.constraint([(on, 1), (u, -1)], upper=0)
        model.constraint([(off, 1), (u, 1)], upper=1)
        if g["minimum_up"] > 1:
            model.constraint([(u, -1), *((v, 1) for v in start[max(0, t - g["minimum_up"] + 1):t + 1])], upper=0)
        if g["minimum_down"] > 1:
            model.constraint([(u, 1), *((v, 1) for v in stop[max(0, t - g["minimum_down"] + 1):t + 1])], upper=1)
        _add_startup_cost(model, g, t, online, on)
    return online, output


def solve(problem: dict, seconds: float, initial: dict | None = None) -> dict | None:
    """Return a Rust-checked witness using SciPy. A supplied start fixes commitment."""
    from . import Limits, check, construct, validate
    from .energy import UnitCommitment

    started = perf_counter()
    if not isfinite(seconds) or seconds < 0:
        raise ValueError("seconds must be finite and nonnegative")
    instance = UnitCommitment(**problem)
    validate(instance)
    first = check(instance, initial) if initial is not None else None
    if first is not None and not first.feasible:
        raise ValueError(f"invalid initial solution: {first.reason}")
    if seconds == 0:
        return initial

    import numpy as np
    from scipy.optimize import Bounds, LinearConstraint, milp
    from scipy.sparse import coo_matrix

    deadline = started + seconds
    horizon = len(instance.demand)
    fleet = instance.generators
    large = len(fleet) * horizon > 6000
    fixed_commitment = initial is not None or large
    if initial is None:
        remaining = max(0.0, deadline - perf_counter())
        initial = construct(instance, limits=Limits(seconds=min(1.0, remaining * 0.2))).solution
        if initial is None and large:
            return None
        first = check(instance, initial) if initial is not None else None

    model = _Model()
    online, output = [], []
    for i, generator in enumerate(fleet):
        if perf_counter() >= deadline:
            return initial
        fixed = initial["online"][i] if fixed_commitment else None
        u, p = _add_unit(model, generator, horizon, fixed)
        online.append(u)
        output.append(p)
    for t, (demand, reserve) in enumerate(zip(instance.demand, instance.reserve)):
        if perf_counter() >= deadline:
            return initial
        model.constraint(((p[t], 1.0) for p in output), lower=demand, upper=demand)
        model.constraint(
            ((u[t], generator["maximum_output"]) for u, generator in zip(online, fleet)),
            lower=demand + reserve,
        )
    matrix = coo_matrix(
        (np.asarray(model.value, dtype=float),
         (np.asarray(model.row, dtype=np.int32), np.asarray(model.column, dtype=np.int32))),
        shape=(len(model.row_lower), len(model.cost)),
    ).tocsc()
    objective = np.asarray(model.cost)
    bounds = Bounds(np.asarray(model.lower), np.asarray(model.upper))
    constraints = LinearConstraint(matrix, np.asarray(model.row_lower), np.asarray(model.row_upper))
    integrality = np.asarray(model.integer, dtype=np.uint8)
    remaining = deadline - perf_counter()
    if remaining <= 0:
        return initial
    result = milp(objective, integrality=integrality, bounds=bounds,
                  constraints=constraints, options={"time_limit": remaining})
    if result.x is None or not np.isfinite(result.x).all():
        return initial
    online_values = result.x[online]
    if np.max(np.abs(online_values - np.rint(online_values))) > 1e-6:
        return initial
    commitment = online_values >= 0.5
    solution = {
        "online": commitment.tolist(),
        "output": np.where(commitment, result.x[output], 0.0).tolist(),
        "available": [
            [generator["maximum_output"] if on else 0.0 for on in row]
            for generator, row in zip(fleet, commitment)
        ],
    }
    audit = check(instance, solution)
    if audit.feasible and (first is None or audit.objective <= first.objective):
        return solution
    return initial
