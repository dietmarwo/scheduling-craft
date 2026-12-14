"""Sparse linear model assembly for the optional energy backends."""
from math import inf

import numpy as np


class LinearModel:
    def __init__(self):
        self.cost = []
        self.lower = []
        self.upper = []
        self.integer = []
        self.starts = [0]
        self.columns = []
        self.weights = []
        self.row_lower = []
        self.row_upper = []

    def variable(self, lower=0.0, upper=inf, cost=0.0, integer=False):
        column = len(self.cost)
        self.cost.append(cost)
        self.lower.append(lower)
        self.upper.append(upper)
        self.integer.append(integer)
        return column

    def row(self, terms, lower=-inf, upper=inf):
        coefficients = {}
        for column, weight in terms:
            coefficients[column] = coefficients.get(column, 0.0) + weight
        for column, weight in coefficients.items():
            if weight:
                self.columns.append(column)
                self.weights.append(weight)
        self.starts.append(len(self.columns))
        self.row_lower.append(lower)
        self.row_upper.append(upper)

    def equality(self, terms, value=0.0):
        self.row(terms, value, value)

    def runner(self, seed, gap=0.0001):
        import highspy as highs

        runner = highs.Highs()
        for key, value in (
            ("output_flag", False), ("threads", 1),
            ("random_seed", seed % (2**31)),
            ("mip_rel_gap", gap), ("mip_feasibility_tolerance", 1e-7),
        ):
            runner.setOptionValue(key, value)
        lp = highs.HighsLp()
        lp.num_col_ = len(self.cost)
        lp.num_row_ = len(self.row_lower)
        lp.col_cost_ = np.asarray(self.cost, dtype=float)
        lp.col_lower_ = np.asarray(self.lower, dtype=float)
        lp.col_upper_ = np.asarray(self.upper, dtype=float)
        lp.row_lower_ = np.asarray(self.row_lower, dtype=float)
        lp.row_upper_ = np.asarray(self.row_upper, dtype=float)
        if any(self.integer):
            lp.integrality_ = [
                highs.HighsVarType.kInteger if binary else highs.HighsVarType.kContinuous
                for binary in self.integer
            ]
        matrix = lp.a_matrix_
        matrix.format_ = highs.MatrixFormat.kRowwise
        matrix.num_row_ = lp.num_row_
        matrix.num_col_ = lp.num_col_
        matrix.start_ = np.asarray(self.starts, dtype=np.int32)
        matrix.index_ = np.asarray(self.columns, dtype=np.int32)
        matrix.value_ = np.asarray(self.weights, dtype=float)
        if runner.passModel(lp) == highs.HighsStatus.kError:
            raise ValueError("HiGHS rejected the energy model")
        return runner

    def solve(self, seconds, seed, gap=0.0001):
        if seconds <= 0:
            return None
        return self.run(self.runner(seed, gap), seconds)

    def run(self, runner, seconds):
        import highspy as highs

        runner.setOptionValue("time_limit", runner.getRunTime() + max(0.0, seconds))
        if runner.run() == highs.HighsStatus.kError:
            raise RuntimeError("HiGHS could not solve the energy model")
        if runner.getInfo().primal_solution_status != highs.SolutionStatus.kSolutionStatusFeasible:
            return None
        solution = np.asarray(runner.getSolution().col_value)
        for column, integer in enumerate(self.integer):
            if integer:
                solution[column] = round(solution[column])
        return solution

    def check(self, values, tolerance=1e-5):
        """Re-evaluate each variable and linear row independently of HiGHS."""
        if len(values) != len(self.cost) or not np.all(np.isfinite(values)):
            raise ValueError("invalid vector length or non-finite decision")
        for i, value in enumerate(values):
            if value < self.lower[i] - tolerance or value > self.upper[i] + tolerance:
                raise ValueError(f"decision {i} violates its bounds")
            if self.integer[i] and abs(value - round(value)) > tolerance:
                raise ValueError(f"decision {i} must be integer")
        for i, (start, stop) in enumerate(zip(self.starts, self.starts[1:])):
            total = sum(self.weights[j] * values[self.columns[j]] for j in range(start, stop))
            if total < self.row_lower[i] - tolerance or total > self.row_upper[i] + tolerance:
                raise ValueError(f"linear row {i} is violated")

    def objective(self, values):
        return float(np.dot(self.cost, values))
