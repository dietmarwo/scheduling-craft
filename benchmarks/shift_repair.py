"""Optional exact optimization of a fixed neighborhood in a checked shift roster."""

from dataclasses import dataclass
from math import inf, isfinite
from time import perf_counter

import scheduling_craft as sc


@dataclass(frozen=True)
class Repair:
    solution: dict
    original_objective: float
    objective: float
    elapsed_seconds: float
    solver_status: int | None
    improved: bool


def repair(problem: sc.roster.ShiftRoster, incumbent: dict, nurses, start: int,
           stop: int, *, seconds: float = 2.0) -> Repair:
    """Reoptimize selected nurses on zero-based days in [start, stop)."""
    clock = perf_counter()
    if not isfinite(seconds) or seconds < 0:
        raise ValueError("seconds must be finite and nonnegative")
    days, shift_count = len(problem.coverage), len(problem.shift_minutes)
    selected = tuple(nurses)
    if (not selected or len(set(selected)) != len(selected)
            or any(type(i) is not int or not 0 <= i < len(problem.nurses) for i in selected)
            or not 0 <= start < stop <= days):
        raise ValueError("invalid nurse set or day window")
    original = sc.check(problem, incumbent)
    if not original.feasible or original.objective is None:
        raise ValueError(f"invalid incumbent: {original.reason}")

    def outcome(solution=incumbent, objective=original.objective, status=None):
        return Repair(solution, original.objective, objective, perf_counter() - clock,
                      status, objective < original.objective)

    if perf_counter() - clock >= seconds:
        return outcome()

    import numpy as np
    from scipy.optimize import Bounds, LinearConstraint, milp
    from scipy.sparse import coo_matrix

    assignments = incumbent["assignments"]
    cost, upper, integral = [], [], []
    rows, cols, data, low, high = [], [], [], [], []

    def variable(coefficient=0., cap=1., binary=True):
        index = len(cost)
        cost.append(coefficient)
        upper.append(cap)
        integral.append(int(binary))
        return index

    def constrain(terms, *, minimum=-inf, maximum=inf):
        constant = 0
        coefficients = {}
        for index, fixed, coefficient in terms:
            if index is None:
                constant += fixed * coefficient
            else:
                coefficients[index] = coefficients.get(index, 0) + coefficient
        if not coefficients:
            return
        for index, coefficient in coefficients.items():
            if coefficient:
                rows.append(len(low))
                cols.append(index)
                data.append(float(coefficient))
        low.append(minimum - constant)
        high.append(maximum - constant)

    start_columns = {}
    for i in selected:
        unavailable = set(problem.nurses[i].get("unavailable", ()))
        for d in range(start, stop):
            for s in range(shift_count):
                start_columns[i, d, s] = variable(cap=float(d not in unavailable))

    def assignment(i, d, s, coefficient=1):
        index = start_columns.get((i, d, s))
        return index, int(assignments[i][d] == s) if index is None else 0, coefficient

    def worked(i, d, coefficient=1):
        if not start <= d < stop:
            return [(None, int(assignments[i][d] is not None), coefficient)]
        return [assignment(i, d, s, coefficient) for s in range(shift_count)]

    def intersections(length):
        return range(max(0, start - length + 1), min(stop, days - length + 1))

    for i in selected:
        if perf_counter() - clock >= seconds:
            return outcome()
        nurse = problem.nurses[i]
        for d in range(start, stop):
            constrain(worked(i, d), maximum=1)
        for s in range(shift_count):
            constrain((assignment(i, d, s) for d in range(days)), maximum=nurse["max_shifts"][s])
        constrain(
            (assignment(i, d, s, minutes) for d in range(days)
             for s, minutes in enumerate(problem.shift_minutes)),
            minimum=nurse["min_minutes"], maximum=nurse["max_minutes"],
        )
        for d in intersections(2):
            for a, b in problem.forbidden_successions:
                constrain([assignment(i, d, a), assignment(i, d + 1, b)], maximum=1)

        longest = nurse["max_work_run"] + 1
        for d in intersections(longest):
            constrain((term for j in range(d, d + longest) for term in worked(i, j)),
                      maximum=longest - 1)
        for working, minimum in ((True, nurse["min_work_run"]), (False, nurse["min_rest_run"])):
            sign = 1 if working else -1
            for interior in range(1, min(minimum, days - 1)):
                for d in intersections(interior + 2):
                    terms = worked(i, d, -sign) + worked(i, d + interior + 1, -sign)
                    terms.extend(term for j in range(d + 1, d + interior + 1)
                                 for term in worked(i, j, sign))
                    constrain(terms, maximum=interior - 1 if working else 1)

        weekends = []
        for sat in range(5, days - 1, 7):
            if sat >= stop or sat + 1 < start:
                weekends.append((None, int(any(assignments[i][d] is not None for d in (sat, sat + 1))), 1))
                continue
            joint = variable()
            weekends.append((joint, 0, 1))
            saturday, sunday = worked(i, sat), worked(i, sat + 1)
            constrain(saturday + [(joint, 0, -1)], maximum=0)
            constrain(sunday + [(joint, 0, -1)], maximum=0)
            constrain(saturday + sunday + [(joint, 0, -1)], minimum=0)
        constrain(weekends, maximum=nurse["max_weekends"])

    for request in problem.requests:
        index = start_columns.get((request["nurse"], request["day"], request["shift"]))
        if index is not None:
            cost[index] += (-1 if request["want"] else 1) * request["penalty"]
    fixed_nurses = set(range(len(problem.nurses))) - set(selected)
    for d in range(start, stop):
        for s, target in enumerate(problem.coverage[d]):
            under = variable(target["under"], target["preferred"], binary=False)
            over = variable(target["over"], len(problem.nurses), binary=False)
            fixed = sum(assignments[i][d] == s for i in fixed_nurses)
            remaining = target["preferred"] - fixed
            terms = [assignment(i, d, s) for i in selected] + [(under, 0, 1), (over, 0, -1)]
            constrain(terms, minimum=remaining, maximum=remaining)

    matrix = coo_matrix((data, (rows, cols)), shape=(len(low), len(cost))).tocsc()
    remaining = seconds - (perf_counter() - clock)
    if remaining <= 0:
        return outcome()
    result = milp(
        np.asarray(cost), integrality=np.asarray(integral),
        bounds=Bounds(np.zeros(len(cost)), np.asarray(upper)),
        constraints=LinearConstraint(matrix, low, high),
        options={"time_limit": remaining},
    )
    if result.x is None or not np.isfinite(result.x).all():
        return outcome(status=result.status)
    proposal = {"assignments": [list(row) for row in assignments]}
    for (i, d, s), column in start_columns.items():
        if s == 0:
            proposal["assignments"][i][d] = None
        if result.x[column] > 0.5:
            proposal["assignments"][i][d] = s
    audit = sc.check(problem, proposal)
    if audit.feasible and audit.objective is not None and audit.objective < original.objective - 1e-7:
        return outcome(proposal, audit.objective, result.status)
    return outcome(status=result.status)
