"""Optional SciPy solver for complete linear robust appointment certificates."""

from collections.abc import Mapping
from dataclasses import asdict
from random import Random
from time import monotonic

import numpy as np
from scipy.optimize import linprog
from scipy.sparse import csr_matrix, coo_matrix, vstack


def _bounds(values, default):
    return np.asarray([default if value is None else value for value in values], dtype=float)


class _FixedOrder:
    def __init__(self, problem):
        self.assignment = np.asarray(problem["assignment_columns"], dtype=int)
        self.times = np.asarray(problem["time_columns"], dtype=int)
        self.objective = np.asarray(problem["objective"], dtype=float)
        self.lower = _bounds(problem["variable_lower"], -np.inf)
        self.upper = _bounds(problem["variable_upper"], np.inf)
        self.offset = problem["objective_offset"]
        self.offsets = np.asarray(problem["row_offsets"], dtype=int)
        self.indices = np.asarray(problem["columns"], dtype=int)
        self.coefficients = np.asarray(problem["coefficients"], dtype=float)
        row_lower = _bounds(problem["row_lower"], -np.inf)
        row_upper = _bounds(problem["row_upper"], np.inf)
        n = len(self.times)
        m = len(self.objective)
        matrix = csr_matrix((self.coefficients, self.indices, self.offsets), shape=(len(row_lower), m))
        self.free = np.ones(m, dtype=bool)
        self.free[self.assignment.ravel()] = False
        if any(self.free[i] for i in problem["integer_columns"]):
            raise ValueError("appointment LP requires every unfixed variable to be continuous")
        equals = row_lower == row_upper
        upper = np.isfinite(row_upper) & ~equals
        lower = np.isfinite(row_lower) & ~equals
        self.eq = matrix[equals]
        self.eq_free = self.eq[:, self.free]
        self.eq_rhs = row_upper[equals]
        self.ineq = vstack((matrix[upper], -matrix[lower]), format="csr")
        self.in_rhs = np.r_[row_upper[upper], -row_lower[lower]]

        self.lower[self.times] = np.maximum(self.lower[self.times], 0.0)
        self.upper[self.times] = np.minimum(self.upper[self.times], problem["horizon"])
        self.lower[self.times[0]] = max(self.lower[self.times[0]], 0.0)
        self.upper[self.times[0]] = min(self.upper[self.times[0]], 0.0)
        # t[i] <= t[i+1], independent of the witness matrix supplied by the caller.
        adjacent = coo_matrix(
            (np.tile([1.0, -1.0], n - 1),
             (np.repeat(np.arange(n - 1), 2), np.ravel(np.c_[self.times[:-1], self.times[1:]]))),
            shape=(n - 1, m),
        ).tocsr()
        self.in_free = vstack((self.ineq[:, self.free], adjacent[:, self.free]), format="csr")
        self.free_bounds = np.c_[self.lower[self.free], self.upper[self.free]]

    def optimize(self, order, seconds):
        n = len(order)
        selected = self.assignment[order, np.arange(n)]
        values = np.zeros(len(self.objective))
        values[selected] = 1.0
        assigned = ~self.free
        if np.any(self.lower[assigned] > values[assigned]) or np.any(self.upper[assigned] < values[assigned]):
            return None
        eq_rhs = self.eq_rhs - np.asarray(self.eq[:, selected].sum(axis=1)).ravel()
        in_rhs = self.in_rhs - np.asarray(self.ineq[:, selected].sum(axis=1)).ravel()
        if not np.any(self.free):
            return None
        result = linprog(
            self.objective[self.free], A_ub=self.in_free,
            b_ub=np.r_[in_rhs, np.zeros(n - 1)], A_eq=self.eq_free, b_eq=eq_rhs,
            bounds=self.free_bounds, method="highs",
            options={"time_limit": seconds, "primal_feasibility_tolerance": 1e-8,
                     "dual_feasibility_tolerance": 1e-8},
        )
        if result.x is None or not np.isfinite(result.x).all():
            return None
        values[self.free] = result.x
        schedule = values[self.times]
        if not self.feasible(values, eq_rhs, in_rhs, schedule):
            return None
        objective = float(self.offset + self.objective @ values)
        if not np.isfinite(objective):
            return None
        return dict(sequence=list(order), schedule=schedule.tolist(), values=values.tolist()), objective

    def feasible(self, values, eq_rhs, in_rhs, schedule):
        free_values = values[self.free]
        tolerance = 1e-6
        eq_activity = self.eq_free @ free_values
        in_activity = self.in_free @ free_values
        return bool(np.all(np.abs(eq_activity - eq_rhs) <= tolerance)
                    and np.all(in_activity <= np.r_[in_rhs, np.zeros(len(schedule) - 1)] + tolerance)
                    and np.all(values >= self.lower - tolerance)
                    and np.all(values <= self.upper + tolerance))


def solve(problem, *, seconds=1.0, max_trials=100, seed=41):
    """Return (complete solution, objective), or None when no witness is found.

    Solve the declared first order and try adjacent appointment swaps. HiGHS
    optimizes appointment times and all remaining columns for each fixed order.
    """
    deadline = monotonic() + max(0.0, float(seconds))
    if max_trials <= 0 or monotonic() >= deadline:
        return None
    data = problem if isinstance(problem, Mapping) else asdict(problem)
    model = _FixedOrder(data)
    order = list(data.get("initial_order") or range(len(model.times)))
    seen = set()
    best = None
    random = Random(seed)
    moves = list(range(len(order) - 1))
    random.shuffle(moves)
    trial = 0

    def optimize(sequence):
        nonlocal trial
        if monotonic() >= deadline or trial >= max_trials or tuple(sequence) in seen:
            return None
        trial += 1
        seen.add(tuple(sequence))
        return model.optimize(sequence, max(0.0, deadline - monotonic()))

    best = optimize(order)
    while moves and trial < max_trials and monotonic() < deadline:
        improved = False
        for index in moves:
            candidate = order.copy()
            candidate[index], candidate[index + 1] = candidate[index + 1], candidate[index]
            next_result = optimize(candidate)
            if next_result is not None and (best is None or next_result[1] < best[1] - 1e-7):
                best, order, improved = next_result, candidate, True
            if trial >= max_trials or monotonic() >= deadline:
                break
        if not improved:
            break
    return best
