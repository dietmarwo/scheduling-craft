"""Optional sparse optimization for regional generation and storage planning."""

from dataclasses import dataclass
from math import floor, isfinite
from time import perf_counter
from typing import Sequence

INF = float("inf")


@dataclass(frozen=True)
class Capacity:
    existing: float
    maximum_new: float
    increment: float
    build_cost: float
    fixed_cost: float = 0
    can_retire: bool = True


@dataclass(frozen=True)
class Storage:
    energy: Capacity
    minimum_duration: float
    maximum_duration: float
    charge_efficiency: float
    discharge_efficiency: float
    loss: float


@dataclass(frozen=True)
class Hydro:
    duration: float
    inflow: Sequence[float]
    spillage: bool = True


@dataclass(frozen=True)
class Commitment:
    unit_size: float
    minimum_up: int
    minimum_down: int
    startup_cost: float
    ramp_convention: str = "minimum_output"
    integral: bool = False


@dataclass(frozen=True)
class Resource:
    zone: int
    power: Capacity
    availability: Sequence[float]
    variable_cost: float
    minimum_output: float = 0
    ramp_up: float = 1
    ramp_down: float = 1
    emissions: float = 0
    renewable: bool = False
    storage: Storage | None = None
    hydro: Hydro | None = None
    commitment: Commitment | None = None


@dataclass(frozen=True)
class Line:
    origin: int
    destination: int
    capacity: Capacity


@dataclass(frozen=True)
class Curtailment:
    zone: int
    maximum_fraction: float
    cost: float


@dataclass(frozen=True)
class Policy:
    renewable_share: float | None = None
    renewable_penalty: float = 0
    emissions_limit: float | None = None
    emissions_penalty: float = 0
    per_period: bool = False


@dataclass(frozen=True)
class GridInvestment:
    demand: Sequence[Sequence[float]]
    period_hours: int
    period_weights: Sequence[float]
    resources: Sequence[Resource]
    lines: Sequence[Line] = ()
    curtailments: Sequence[Curtailment] = ()
    policy: Policy = Policy()


@dataclass(frozen=True)
class ClusterInvestment(GridInvestment):
    """Grid investment with independently rated thermal clusters."""


class _Matrix:
    def __init__(self, np, entry_limit):
        self.np = np
        self.lower, self.upper, self.cost = [], [], []
        self.row_lower, self.row_upper = [], []
        self.r, self.c, self.v = [], [], []
        self.integer = []
        self.variables = {}
        self.size = self.rows = self.entries = 0
        self.limit = entry_limit

    def add(self, name, key, n=1, *, lb=0, ub=INF, cost=0, integer=False):
        np = self.np
        if n > self.limit - self.size:
            raise ValueError("dispatch witness exceeds the configured entry limit")
        indices = np.arange(self.size, self.size + n, dtype=np.int32)
        self.size += n
        for target, value in ((self.lower, lb), (self.upper, ub), (self.cost, cost)):
            target.append(np.broadcast_to(value, (n,)))
        if integer:
            self.integer.extend(indices)
        self.variables.setdefault(name, {})[key] = indices
        return indices

    def row(self, *terms, lb=-INF, ub=INF, n=1):
        np = self.np
        if n > self.limit - self.rows:
            raise ValueError("dispatch matrix exceeds the configured row limit")
        indices = np.arange(self.rows, self.rows + n, dtype=np.int32)
        self.rows += n
        self.row_lower.append(np.broadcast_to(lb, (n,)))
        self.row_upper.append(np.broadcast_to(ub, (n,)))
        for columns, coefficients in terms:
            if np.isscalar(coefficients) and coefficients == 0:
                continue
            self.entries += n
            if self.entries > self.limit:
                raise ValueError("dispatch matrix exceeds the configured entry limit")
            self.r.append(indices)
            self.c.append(np.broadcast_to(columns, (n,)))
            self.v.append(np.broadcast_to(coefficients, (n,)))

    def policy_row(self, terms, *, lb=-INF, ub=INF):
        np = self.np
        self.row_lower.append(np.asarray([lb]))
        self.row_upper.append(np.asarray([ub]))
        for columns, coefficients in terms:
            n = len(columns)
            self.entries += n
            if self.entries > self.limit:
                raise ValueError("dispatch matrix exceeds the configured entry limit")
            self.r.append(np.full(n, self.rows, dtype=np.int32))
            self.c.append(columns)
            self.v.append(np.broadcast_to(coefficients, (n,)))
        self.rows += 1

    def finish(self):
        from scipy.sparse import coo_matrix

        np = self.np
        def join(parts):
            return np.concatenate(parts) if parts else np.empty(0, dtype=np.int32)

        matrix = coo_matrix(
            (join(self.v), (join(self.r), join(self.c))), shape=(self.rows, self.size),
        ).tocsc()
        matrix.eliminate_zeros()
        self.r.clear()
        self.c.clear()
        self.v.clear()
        self.lower, self.upper, self.cost, self.row_lower, self.row_upper = (
            join(a).astype(float) for a in
            (self.lower, self.upper, self.cost, self.row_lower, self.row_upper)
        )
        self.integer = np.asarray(self.integer, dtype=np.int32)
        return matrix


def _nonnegative(*values):
    return all(isfinite(x) and x >= 0 for x in values)


def validate(problem):
    """Raise ValueError for invalid dimensions or physical parameters."""
    n = len(problem.period_weights) * problem.period_hours
    if (
        type(problem.period_hours) is not int or n <= 0 or len(problem.demand) == 0
        or not _nonnegative(*problem.period_weights)
        or any(len(values) != n or not _nonnegative(*values) for values in problem.demand)
    ):
        raise ValueError("invalid hourly demand or period weights")

    def capacity(cap):
        if not _nonnegative(cap.existing, cap.maximum_new, cap.build_cost, cap.fixed_cost):
            raise ValueError("capacity and fixed costs must be finite and nonnegative")
        if not isfinite(cap.increment) or cap.increment <= 0:
            raise ValueError("investment increment must be finite and positive")

    def zone(value):
        if type(value) is not int or not 0 <= value < len(problem.demand):
            raise ValueError("zone index is out of bounds")

    for resource in problem.resources:
        zone(resource.zone)
        capacity(resource.power)
        if (
            len(resource.availability) != n or not _nonnegative(*resource.availability)
            or max(resource.availability) > 1 or not isfinite(resource.variable_cost)
            or not _nonnegative(resource.minimum_output, resource.ramp_up, resource.ramp_down,
                                resource.emissions) or resource.minimum_output > 1
        ):
            raise ValueError("invalid generation profile or resource parameter")
        if resource.storage is not None:
            s = resource.storage
            capacity(s.energy)
            if (not _nonnegative(s.minimum_duration, s.maximum_duration)
                or s.minimum_duration > s.maximum_duration
                or not 0 < s.charge_efficiency <= 1 or not 0 < s.discharge_efficiency <= 1
                or not 0 <= s.loss <= 1):
                raise ValueError("invalid storage duration or efficiency")
        if resource.hydro is not None:
            h = resource.hydro
            if len(h.inflow) != n or not _nonnegative(h.duration, *h.inflow) or resource.storage:
                raise ValueError("invalid hydro reservoir parameters")
        if resource.commitment is not None:
            u = resource.commitment
            if (
                not isfinite(u.unit_size) or u.unit_size <= 0 or not _nonnegative(u.startup_cost)
                or any(type(k) is not int or k < 0 for k in (u.minimum_up, u.minimum_down))
                or u.ramp_convention not in ("minimum_output", "online_before_start", "symmetric")
            ):
                raise ValueError("invalid clustered commitment parameters")
    for line in problem.lines:
        zone(line.origin)
        zone(line.destination)
        capacity(line.capacity)
        if line.origin == line.destination or line.capacity.can_retire:
            raise ValueError("lines require distinct endpoints and no retirement")
    for segment in problem.curtailments:
        zone(segment.zone)
        if not 0 <= segment.maximum_fraction <= 1 or not _nonnegative(segment.cost):
            raise ValueError("invalid curtailment segment")
    p = problem.policy
    if (
        p.renewable_share is not None and not 0 <= p.renewable_share <= 1
        or p.emissions_limit is not None and not _nonnegative(p.emissions_limit)
        or not _nonnegative(p.renewable_penalty, p.emissions_penalty)
    ):
        raise ValueError("invalid renewable or emissions policy")


def _capacity(model, kind, index, spec, *, transmission=False):
    increment = spec.increment
    build = model.add(kind + "_build", index, ub=floor(spec.maximum_new / increment + 1e-10),
                      cost=spec.build_cost * increment, integer=True)
    total = model.add(kind, index, cost=spec.fixed_cost)
    terms = [(total, 1), (build, -increment)]
    if not transmission:
        retirement_limit = floor(spec.existing / increment + 1e-10) if spec.can_retire else 0
        retire = model.add(kind + "_retire", index, ub=retirement_limit, integer=True)
        terms.append((retire, increment))
    model.row(*terms, lb=spec.existing, ub=spec.existing)
    return total


def _build(problem, np, entry_limit, pooled=False):
    m = _Matrix(np, entry_limit)
    weeks, width = len(problem.period_weights), problem.period_hours
    hours = width * weeks
    times = np.arange(hours)
    blocks = times.reshape(weeks, width)
    prev = np.roll(blocks, 1, axis=1).ravel()
    weights = np.repeat(np.asarray(problem.period_weights) / width, width)
    load = np.asarray(problem.demand, dtype=float)
    zones = [[] for _ in problem.demand]
    renewable, emissions = [], []

    for g, resource in enumerate(problem.resources):
        power = _capacity(m, "power", g, resource.power)
        available = np.asarray(resource.availability)
        gen = m.add("generation", g, hours, cost=resource.variable_cost * weights)
        zones[resource.zone].append((gen, 1))
        if resource.renewable:
            renewable.append((gen, weights))
        if resource.emissions:
            emissions.append((gen, resource.emissions * weights))
        u = resource.commitment
        if u is not None:
            unit, low = u.unit_size, resource.minimum_output
            if pooled:
                on = m.add("online", g, weeks, integer=u.integral)
                on = np.repeat(on, width)
                m.variables["online"][g] = on
                start = m.add("start", g, 1, ub=0).repeat(hours)
                shut = m.add("shutdown", g, 1, ub=0).repeat(hours)
                m.variables["start"][g], m.variables["shutdown"][g] = start, shut
                m.row((on[::width], unit), (power, -1), ub=0, n=weeks)
            else:
                on = m.add("online", g, hours, integer=u.integral)
                start = m.add("start", g, hours, cost=u.startup_cost * weights, integer=u.integral)
                shut = m.add("shutdown", g, hours, integer=u.integral)
                for status in (on, start, shut):
                    m.row((status, unit), (power, -1), ub=0, n=hours)
                m.row((on, 1), (on[prev], -1), (start, -1), (shut, 1), lb=0, ub=0, n=hours)
                for duration, events, terms in (
                    (u.minimum_up, start, [(on, -1)]),
                    (u.minimum_down, shut, [(on, 1), (power, -1 / unit)]),
                ):
                    if duration:
                        full_cycles, remainder = divmod(duration, width)
                        past = [
                            (events[np.roll(blocks, k, axis=1).ravel()], full_cycles + (k < remainder))
                            for k in range(min(width, duration))
                        ]
                        m.row(*terms, *past, ub=0, n=hours)
            m.row((gen, 1), (on, -unit * available), ub=0, n=hours)
            m.row((gen, -1), (on, unit * low), ub=0, n=hours)
            ru, rd = resource.ramp_up, resource.ramp_down
            for increase, rate in ((True, ru), (False, rd)):
                direction = 1 if increase else -1
                terms = [(gen, direction), (gen[prev], -direction)]
                if pooled:
                    terms.append((on, -unit * rate))
                elif u.ramp_convention == "online_before_start":
                    online, event = (on[prev], start) if increase else (on, shut)
                    terms.extend(((online, -unit * rate), (event, -unit * rate)))
                else:
                    event, opposing = (
                        (start, shut) if increase or u.ramp_convention == "symmetric" else (shut, start)
                    )
                    startup_ramp = np.minimum(available, max(low, rate))
                    terms.extend(((on, -unit * rate), (start, unit * rate),
                                  (event, -unit * startup_ramp), (opposing, unit * low)))
                m.row(*terms, ub=0, n=hours)
        else:
            m.row((gen, 1), (power, -available), ub=0, n=hours)
            for direction, rate in ((1, resource.ramp_up), (-1, resource.ramp_down)):
                if rate < max(available):
                    m.row((gen, direction), (gen[prev], -direction), (power, -rate), ub=0, n=hours)
            if resource.storage is None and resource.hydro is None and resource.minimum_output:
                m.row((gen, -1), (power, resource.minimum_output), ub=0, n=hours)

        if resource.storage is not None:
            s = resource.storage
            energy = _capacity(m, "energy", g, s.energy)
            draw = m.add("withdrawal", g, hours, cost=resource.variable_cost * weights)
            charge = m.add("charge", g, hours)
            zones[resource.zone].append((draw, -1))
            if resource.emissions:
                emissions.append((draw, resource.emissions * weights))
            for relation, duration in ((1, s.minimum_duration), (-1, s.maximum_duration)):
                m.row((power, relation * duration), (energy, -relation), ub=0)
            m.row((draw, 1), (power, -available), ub=0, n=hours)
            m.row((gen, 1), (draw, 1), (power, -1), ub=0, n=hours)
            m.row((charge, 1), (draw, s.charge_efficiency), (energy, -1), ub=0, n=hours)
            m.row((gen, 1), (charge, -s.discharge_efficiency), ub=0, n=hours)
            m.row((charge, 1), (charge[prev], s.loss - 1), (draw, -s.charge_efficiency),
                  (gen, 1 / s.discharge_efficiency), lb=0, ub=0, n=hours)

        if resource.hydro is not None:
            h = resource.hydro
            level = m.add("level", g, hours)
            discharge = [(gen, 1)]
            if h.spillage:
                discharge.append((m.add("spill", g, hours), 1))
            m.row((level, 1), (power, -h.duration), ub=0, n=hours)
            m.row(*discharge, (level, 1), (level[prev], -1),
                  (power, -np.asarray(h.inflow)), lb=0, ub=0, n=hours)
            if resource.minimum_output:
                m.row(*discharge, (power, -resource.minimum_output), lb=0, n=hours)

    for j, line in enumerate(problem.lines):
        power = _capacity(m, "line", j, line.capacity, transmission=True)
        flow = m.add("flow", j, hours, lb=-INF)
        zones[line.origin].append((flow, -1))
        zones[line.destination].append((flow, 1))
        for sign in (-1, 1):
            m.row((flow, sign), (power, -1), ub=0, n=hours)

    for j, segment in enumerate(problem.curtailments):
        lost = m.add("unserved", j, hours, ub=segment.maximum_fraction * load[segment.zone],
                     cost=segment.cost * weights)
        zones[segment.zone].append((lost, 1))
    for demand, terms in zip(load, zones):
        m.row(*terms, lb=demand, ub=demand, n=hours)

    p = problem.policy
    for label, terms, quantity, penalty, sign in (
        ("renewable_slack", renewable, p.renewable_share, p.renewable_penalty, 1),
        ("emissions_slack", emissions, p.emissions_limit, p.emissions_penalty, -1),
    ):
        if quantity is None:
            continue
        slack = m.add(label, 0, weeks, cost=penalty)
        periods = [slice(w * width, (w + 1) * width) for w in range(weeks)]
        for hours_slice, policy_slack in (
            zip(periods, np.split(slack, weeks)) if p.per_period else [(slice(None), slack)]
        ):
            target = quantity * (load[:, hours_slice] @ weights[hours_slice]).sum()
            coefficients = [(idx[hours_slice], -sign * coeff[hours_slice]) for idx, coeff in terms]
            m.policy_row(coefficients + [(policy_slack, -1)], ub=-sign * target)
    return m, m.finish()


def _run(model, matrix, deadline, seed, *, fixed=None, mixed=False, simplex=False):
    import highspy
    import numpy as np

    seconds = deadline - perf_counter()
    if seconds <= 0:
        return None
    if model.size == 0:
        empty = np.zeros(0)
        return empty if _feasible(model, matrix, empty, tolerance=1e-6) else None
    lp = highspy.HighsLp()
    lp.num_col_, lp.num_row_ = model.size, model.rows
    scale = max(1.0, float(np.max(np.abs(model.cost))) / 1e5)
    lp.col_cost_ = model.cost / scale
    lower, upper = model.lower.copy(), model.upper.copy()
    if fixed is not None:
        lower[model.integer] = upper[model.integer] = fixed
    lp.col_lower_, lp.col_upper_ = lower, upper
    lp.row_lower_, lp.row_upper_ = model.row_lower, model.row_upper
    lp.a_matrix_.format_ = highspy.MatrixFormat.kColwise
    lp.a_matrix_.num_col_, lp.a_matrix_.num_row_ = model.size, model.rows
    lp.a_matrix_.start_ = matrix.indptr
    lp.a_matrix_.index_ = matrix.indices
    lp.a_matrix_.value_ = matrix.data
    if mixed:
        integrality = [highspy.HighsVarType.kContinuous] * model.size
        for index in model.integer:
            integrality[index] = highspy.HighsVarType.kInteger
        lp.integrality_ = integrality

    solver = highspy.Highs()
    for name, value in (
        ("output_flag", False), ("threads", 1), ("random_seed", seed % (2**31)),
        ("time_limit", seconds), ("primal_feasibility_tolerance", 1e-8),
        ("mip_feasibility_tolerance", 1e-8), ("mip_rel_gap", 0.005),
    ):
        solver.setOptionValue(name, value)
    if not mixed and not simplex:
        solver.setOptionValue("solver", "ipm")
        solver.setOptionValue("run_crossover", "off")
    solver.passModel(lp)
    remaining = deadline - perf_counter()
    if remaining <= 0:
        return None
    solver.setOptionValue("time_limit", remaining)
    solver.run()
    solution = solver.getSolution()
    if solution.value_valid:
        x = np.asarray(solution.col_value)
        x[np.abs(x) <= 1e-9] = 0.0
        x = np.minimum(np.maximum(x, lower), upper)
        if mixed:
            x[model.integer] = np.rint(x[model.integer])
        if _feasible(model, matrix, x, tolerance=1e-6, integral=mixed or fixed is not None):
            return x
    return None


def _feasible(model, matrix, values, *, tolerance, integral=True):
    np = model.np
    if not np.all(np.isfinite(values)):
        return False
    if np.any(values < model.lower - tolerance) or np.any(values > model.upper + tolerance):
        return False
    if integral and np.any(abs(values[model.integer] - np.rint(values[model.integer])) > tolerance):
        return False
    balance = matrix @ values
    return bool(np.all(balance >= model.row_lower - tolerance)
                and np.all(balance <= model.row_upper + tolerance))


def _rounded(problem, model, values, conservative):
    from math import ceil

    np = model.np
    rounded = values.copy()
    indices = model.integer
    if conservative:
        rounded[indices] = np.ceil(values[indices] - 1e-6)
        for name in ("power_retire", "energy_retire"):
            for index in model.variables.get(name, {}).values():
                rounded[index] = np.floor(values[index] + 1e-6)
    else:
        rounded[indices] = np.rint(values[indices])
    rounded[indices] = np.maximum(model.lower[indices], np.minimum(model.upper[indices], rounded[indices]))
    for g, resource in enumerate(problem.resources):
        storage = resource.storage
        if storage is None:
            continue
        vars_ = model.variables
        p = resource.power
        e = storage.energy
        pbuild, pretire = int(vars_["power_build"][g][0]), int(vars_["power_retire"][g][0])
        ebuild, eretire = int(vars_["energy_build"][g][0]), int(vars_["energy_retire"][g][0])
        net_e = rounded[ebuild] - rounded[eretire]
        net_p = int(rounded[pbuild] - rounded[pretire])
        offsets = [0] + [k for d in range(1, 9) for k in (d, -d)]
        for offset in offsets:
            candidate = net_p + offset
            if not -model.upper[pretire] <= candidate <= model.upper[pbuild]:
                continue
            capacity = p.existing + p.increment * candidate
            minimum = max(-model.upper[eretire], ceil(
                (capacity * storage.minimum_duration - e.existing) / e.increment - 1e-8))
            maximum = min(model.upper[ebuild], floor(
                (capacity * storage.maximum_duration - e.existing) / e.increment + 1e-8))
            if minimum <= maximum:
                chosen_energy = min(maximum, max(minimum, net_e))
                rounded[pbuild], rounded[pretire] = max(0, candidate), max(0, -candidate)
                rounded[ebuild], rounded[eretire] = max(0, chosen_energy), max(0, -chosen_energy)
                break
    return rounded[indices]


def _unpack(model, values):
    return {
        field: {index: values[columns].tolist() for index, columns in groups.items()}
        for field, groups in model.variables.items()
    }


def solve(problem, seconds=10.0, *, seed=41, entry_limit=6_000_000):
    """Return an audited capacity and dispatch plan with its annualized cost.

    The planning horizon is cyclic within each period. Install the mip extra.
    A restricted first pass keeps commitment constant within each period.
    Full-hour dispatch can subsequently replace that feasible incumbent.
    """
    if not _nonnegative(seconds) or type(entry_limit) is not int or entry_limit <= 0:
        raise ValueError("invalid time or matrix limit")
    deadline = perf_counter() + seconds - min(0.7, 0.07 * seconds)
    validate(problem)
    if seconds == 0:
        return None
    import numpy as np

    construction_start = perf_counter()
    quick_deadline = construction_start + 0.3 * (deadline - construction_start)
    plan = _construct(problem, quick_deadline, entry_limit, seed)
    if plan is None and perf_counter() < deadline:
        repair_deadline = construction_start + 0.92 * (deadline - construction_start)
        plan = _construct(problem, repair_deadline, entry_limit, seed, top_band=True, use_storage=True)
    best = None
    if plan is not None:
        try:
            best = {"objective": check(problem, plan, entry_limit=entry_limit), "solution": plan}
        except ValueError:
            pass
    for pooled in ((False,) if best is not None else (True, False)):
        phase_start = perf_counter()
        if phase_start >= deadline or best is not None and deadline - phase_start < 1.0:
            break
        stage = deadline
        if pooled and seconds >= 2:
            stage = phase_start + 0.55 * (deadline - phase_start)
        model, matrix = _build(problem, np, entry_limit, pooled=pooled)
        remaining = stage - perf_counter()
        relaxed = _run(model, matrix, perf_counter() + 0.55 * remaining, seed)
        if relaxed is not None and best is not None and model.cost @ relaxed >= best["objective"]:
            continue
        candidates = []
        if relaxed is not None:
            candidates.append(_rounded(problem, model, relaxed, False))
            rounded = _rounded(problem, model, relaxed, True)
            if not np.array_equal(candidates[0], rounded):
                candidates.append(rounded)
        if best is not None:
            prior = np.zeros(model.size)
            for name, groups in best["solution"].items():
                if name not in model.variables:
                    continue
                for index, values in groups.items():
                    prior[model.variables[name][index]] = values
            candidates.append(prior[model.integer])
        if not candidates and pooled:
            candidates.append(np.zeros(len(model.integer)))
        for i, fixed in enumerate(candidates):
            remaining = stage - perf_counter()
            candidate = _run(model, matrix, perf_counter() + remaining / (len(candidates) - i),
                             seed, fixed=fixed)
            if candidate is not None:
                objective = float(model.cost @ candidate)
                if best is None or objective < best["objective"]:
                    best = {"objective": objective, "solution": _unpack(model, candidate)}
                if pooled:
                    break
        if best is None and perf_counter() < stage:
            candidate = _run(model, matrix, stage, seed, mixed=True)
            if candidate is not None:
                best = {"objective": float(model.cost @ candidate), "solution": _unpack(model, candidate)}
    return best


def check(problem, solution, *, entry_limit=6_000_000):
    """Audit a complete plan and return its independently recomputed cost."""
    import numpy as np

    validate(problem)
    model, matrix = _build(problem, np, entry_limit)
    if set(solution) != set(model.variables):
        raise ValueError("dispatch plan has missing or unknown fields")
    values = np.zeros(model.size)
    for name, groups in model.variables.items():
        if set(solution[name]) != set(groups):
            raise ValueError(f"dispatch plan has missing or unknown {name} groups")
        for index, columns in groups.items():
            data = solution[name][index]
            if len(data) != len(columns):
                raise ValueError(f"wrong number of {name} decisions")
            values[columns] = data
    if not _feasible(model, matrix, values, tolerance=1e-6):
        raise ValueError("dispatch plan violates a capacity, balance, or operating constraint")
    return float(model.cost @ values)


def _hydro_profiles(problem, np, deadline, entry_limit, seed):
    """Solve each independent reservoir at one MW to obtain a scalable trace."""
    result = {}
    weeks, width = len(problem.period_weights), problem.period_hours
    hours = weeks * width
    prev = np.roll(np.arange(hours).reshape(weeks, width), 1, axis=1).ravel()
    for index, resource in enumerate(problem.resources):
        h = resource.hydro
        if h is None:
            continue
        inflow, avail = np.asarray(h.inflow), np.asarray(resource.availability)
        if (np.all(inflow <= avail) and np.all(inflow >= resource.minimum_output)
            and np.all(inflow - inflow[prev] <= resource.ramp_up)
            and np.all(inflow[prev] - inflow <= resource.ramp_down)):
            result[index] = (inflow, np.zeros(hours), np.zeros(hours))
            continue
        m = _Matrix(np, entry_limit)
        gen = m.add("generation", index, hours, ub=avail, cost=-1)
        level = m.add("level", index, hours, ub=h.duration)
        spill = m.add("spill", index, hours, ub=INF if h.spillage else 0)
        m.row((gen, 1), (spill, 1), (level, 1), (level[prev], -1), lb=inflow, ub=inflow, n=hours)
        m.row((gen, 1), (spill, 1), lb=resource.minimum_output, n=hours)
        m.row((gen, 1), (gen[prev], -1), ub=resource.ramp_up, n=hours)
        m.row((gen, -1), (gen[prev], 1), ub=resource.ramp_down, n=hours)
        mat = m.finish()
        values = _run(m, mat, deadline, seed, simplex=True)
        if values is None:
            return None
        result[index] = (values[gen], values[level], values[spill])
    return result


def _construct(problem, deadline, entry_limit, seed, *, top_band=False, use_storage=False):
    """Choose capacities and cyclic commitment from firm generation bands."""
    import numpy as np

    weeks, width = len(problem.period_weights), problem.period_hours
    hours = weeks * width
    profiles = _hydro_profiles(problem, np, deadline, entry_limit, seed)
    if profiles is None:
        return None
    load = np.asarray(problem.demand, dtype=float)
    weights = np.repeat(np.asarray(problem.period_weights) / width, width)
    prev = np.roll(np.arange(hours).reshape(weeks, width), 1, axis=1).ravel()
    m = _Matrix(np, entry_limit)
    low_terms = [[] for _ in load]
    high_terms = [[] for _ in load]
    balance_terms = [[] for _ in load]
    bounds = {}

    for index, r in enumerate(problem.resources):
        power = _capacity(m, "power", index, r.power)
        if r.storage is not None:
            s = r.storage
            energy = _capacity(m, "energy", index, s.energy)
            m.row((energy, 1), (power, -s.minimum_duration), lb=0)
            m.row((energy, 1), (power, -s.maximum_duration), ub=0)
            if use_storage:
                draw = m.add("withdrawal", index, hours, cost=r.variable_cost * weights)
                gen = m.add("generation", index, hours, cost=r.variable_cost * weights)
                charge = m.add("charge", index, hours)
                available = np.asarray(r.availability)
                m.row((draw, 1), (power, -available), ub=0, n=hours)
                m.row((gen, 1), (power, -available), ub=0, n=hours)
                m.row((gen, 1), (draw, 1), (power, -1), ub=0, n=hours)
                m.row((charge, 1), (draw, s.charge_efficiency), (energy, -1), ub=0, n=hours)
                m.row((gen, 1), (charge, -s.discharge_efficiency), ub=0, n=hours)
                m.row((charge, 1), (charge[prev], s.loss - 1), (draw, -s.charge_efficiency),
                      (gen, 1 / s.discharge_efficiency), lb=0, ub=0, n=hours)
                for direction, rate in ((1, r.ramp_up), (-1, r.ramp_down)):
                    if rate < max(available):
                        m.row((gen, direction), (gen[prev], -direction), (power, -rate), ub=0, n=hours)
                balance_terms[r.zone].extend(((gen, 1), (draw, -1)))
            continue
        working = power
        low = np.full(hours, r.minimum_output)
        top = np.asarray(r.availability)
        ramp = min(r.ramp_up, r.ramp_down)
        if r.commitment:
            u = r.commitment
            online = m.add("online", index, weeks, integer=u.integral)
            m.row((online, u.unit_size), (power, -1), ub=0, n=weeks)
            working = np.repeat(online, width)
            # Use a separate rating for each representative period, including
            # a tighter band when the capacity can vary rapidly within it.
            if top_band:
                highest = np.repeat(top.reshape(weeks, width).max(axis=1), width)
                lowest = np.repeat(top.reshape(weeks, width).min(axis=1), width)
                low = np.maximum(low, np.minimum(lowest, highest - ramp))
            top = np.minimum(top, low + ramp)
            if np.any(top < low):
                m.row((working[top < low], 1), ub=0, n=int(np.count_nonzero(top < low)))
            low, top = low * u.unit_size, top * u.unit_size
        elif r.hydro:
            low = top = profiles[index][0]
        else:
            top = np.minimum(top, r.minimum_output + ramp)
        low_terms[r.zone].append((working, low))
        high_terms[r.zone].append((working, top))
        bounds[index] = (working, low, top)
    for index, line in enumerate(problem.lines):
        power = _capacity(m, "line", index, line.capacity, transmission=True)
        flow = m.add("flow", index, hours, lb=-INF)
        m.row((flow, 1), (power, -1), ub=0, n=hours)
        m.row((flow, -1), (power, -1), ub=0, n=hours)
        balance_terms[line.origin].append((flow, -1))
        balance_terms[line.destination].append((flow, 1))
    for index, segment in enumerate(problem.curtailments):
        ceiling = segment.maximum_fraction * load[segment.zone]
        lost = m.add("unserved", index, hours, ub=ceiling, cost=segment.cost * weights)
        balance_terms[segment.zone].append((lost, 1))
    for demand, low, high, terms in zip(load, low_terms, high_terms, balance_terms):
        m.row(*low, *terms, ub=demand, n=hours)
        m.row(*high, *terms, lb=demand, n=hours)
    mat = m.finish()
    start = perf_counter()
    first_deadline = start + (0.69 if use_storage else 0.45) * (deadline - start)
    lp = _run(m, mat, first_deadline, seed, simplex=True)
    if lp is None and not use_storage:
        return None
    values = None
    if lp is not None:
        for attempt, conservative in enumerate((use_storage, not use_storage)):
            fixed = _rounded(problem, m, lp, conservative)
            start = perf_counter()
            repair_deadline = start + (0.85 if use_storage else 0.55) * (deadline - start)
            if attempt:
                repair_deadline = deadline
            values = _run(m, mat, repair_deadline, seed, fixed=fixed, simplex=True)
            if values is not None:
                break
    if values is None:
        values = _run(m, mat, deadline, seed, mixed=True)
    if values is None:
        return None

    plan = _unpack(m, values)
    remaining = load.copy()
    for j, line in enumerate(problem.lines):
        flow = values[m.variables["flow"][j]]
        remaining[line.origin] += flow
        remaining[line.destination] -= flow
    for j, segment in enumerate(problem.curtailments):
        remaining[segment.zone] -= values[m.variables["unserved"][j]]
    plan.setdefault("generation", {})
    headroom = {}
    for index, r in enumerate(problem.resources):
        if index in bounds:
            working, low, top = bounds[index]
            floor_ = values[working] * low
            headroom[index] = np.maximum(0, values[working] * top - floor_)
            plan["generation"][index] = floor_
            remaining[r.zone] -= floor_
        elif use_storage and r.storage:
            plan["generation"][index] = np.asarray(plan["generation"][index])
            remaining[r.zone] += np.asarray(plan["withdrawal"][index]) - plan["generation"][index]
        else:
            plan["generation"][index] = np.zeros(hours)
        if r.hydro:
            power = plan["power"][index][0]
            plan.setdefault("level", {})[index] = (profiles[index][1] * power).tolist()
            if r.hydro.spillage:
                plan.setdefault("spill", {})[index] = (profiles[index][2] * power).tolist()
        if r.storage and not use_storage:
            for field in ("withdrawal", "charge"):
                plan.setdefault(field, {})[index] = [0.0] * hours
        if r.commitment:
            plan["online"][index] = np.repeat(plan["online"][index], width).tolist()
            for field in ("start", "shutdown"):
                plan.setdefault(field, {})[index] = [0.0] * hours
    p = problem.policy
    for index in sorted(headroom, key=lambda i: (
        problem.resources[i].variable_cost
        + (problem.resources[i].emissions * p.emissions_penalty if p.emissions_limit is not None else 0)
        - (p.renewable_penalty if p.renewable_share is not None and problem.resources[i].renewable else 0)
    )):
        r = problem.resources[index]
        addition = np.minimum(headroom[index], np.maximum(0, remaining[r.zone]))
        plan["generation"][index] += addition
        remaining[r.zone] -= addition
    components = (
        ("renewable_slack", p.renewable_share, 1, [
            gen for i, gen in plan["generation"].items() if problem.resources[i].renewable
        ]),
        ("emissions_slack", p.emissions_limit, -1, [
            gen * problem.resources[i].emissions for i, gen in plan["generation"].items()
            if problem.resources[i].emissions
        ] + [
            np.asarray(draw) * problem.resources[i].emissions
            for i, draw in plan.get("withdrawal", {}).items() if problem.resources[i].emissions
        ]),
    )
    for field, quantity, sign, terms in components:
        if quantity is None:
            continue
        actual = np.sum(terms, axis=0) if terms else np.zeros(hours)
        gap = sign * (quantity * np.sum(load, axis=0) - actual) * weights
        slack = np.maximum(0, gap.reshape(weeks, width).sum(axis=1))
        if not p.per_period:
            slack[:] = 0
            slack[0] = max(0, gap.sum())
        plan[field] = {0: slack.tolist()}
    plan["generation"] = {i: x.tolist() for i, x in plan["generation"].items()}
    return plan
