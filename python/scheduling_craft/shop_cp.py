"""Optional OR-Tools CP-SAT control for the fixed-route job shop."""

import importlib.util
import json
import math
import subprocess
import sys

from . import check, shop, validate


def solve(problem: dict, seconds: float) -> dict | None:
    """Return a checked start-time witness, or None if no incumbent was found.

    `problem` uses the same fields as `shop.JobShop`. The time allowance
    applies to CP-SAT search. Install `ortools` to use this control.
    """
    typed = shop.JobShop(**problem)
    validate(typed)
    if type(seconds) not in (int, float) or not math.isfinite(seconds) or seconds < 0:
        raise ValueError("seconds must be finite and nonnegative")
    if seconds == 0:
        return None

    # Some OR-Tools wheels bundle a libhighs incompatible with highspy.
    # A fresh interpreter keeps both native libraries out of each other's process.
    if importlib.util.find_spec("ortools") is None:
        raise ImportError("install the cp extra to use the job shop control")
    worker = subprocess.run(
        [sys.executable, "-m", "scheduling_craft.shop_cp"],
        input=json.dumps([problem, seconds], allow_nan=False),
        capture_output=True, text=True, timeout=seconds + 30.0,
    )
    if worker.returncode:
        raise RuntimeError(f"CP-SAT worker failed: {worker.stderr[-1000:]}")
    result = json.loads(worker.stdout)
    if "error" in result:
        raise ValueError(result["error"])
    answer = result["solution"]
    if answer is not None and not check(typed, answer).feasible:
        raise RuntimeError("CP-SAT worker returned an invalid schedule")
    return answer


def _solve(problem, seconds):
    from ortools.sat.python import cp_model
    typed = shop.JobShop(**problem)
    validate(typed)

    jobs = problem["jobs"]
    horizon = max(job["release_date"] for job in jobs) + sum(
        op["duration"] for job in jobs for op in job["operations"]
    )
    tardiness_bounds = [max(0, horizon - job["due_date"]) for job in jobs]
    objective_bound = sum(job["weight"] * bound for job, bound in zip(jobs, tardiness_bounds))
    integer_max = (1 << 63) - 1
    if max(horizon, objective_bound) > integer_max:
        raise ValueError("job shop exceeds CP-SAT's integer range")

    model = cp_model.CpModel()
    machines = [[] for _ in range(problem["machine_count"])]
    starts = []
    cost_terms = []
    for j, job in enumerate(jobs):
        ready = job["release_date"]
        row = []
        for i, op in enumerate(job["operations"]):
            duration = op["duration"]
            start = model.new_int_var(job["release_date"], horizon - duration, f"start_{j}_{i}")
            end = model.new_int_var(job["release_date"] + duration, horizon, f"end_{j}_{i}")
            interval = model.new_interval_var(start, duration, end, f"operation_{j}_{i}")
            machines[op["machine"]].append(interval)
            model.add(start >= ready)
            ready = end
            row.append(start)
        starts.append(row)
        if tardiness_bounds[j]:
            late = model.new_int_var(0, tardiness_bounds[j], f"tardiness_{j}")
            model.add_max_equality(late, [ready - job["due_date"], 0])
            cost_terms.append(job["weight"] * late)

    for intervals in machines:
        if len(intervals) > 1:
            model.add_no_overlap(intervals)
    model.minimize(sum(cost_terms))
    error = model.validate()
    if error:
        raise ValueError(f"invalid CP-SAT job shop model: {error}")

    solver = cp_model.CpSolver()
    solver.parameters.max_time_in_seconds = seconds
    solver.parameters.num_search_workers = 1
    status = solver.solve(model)
    if status not in (cp_model.FEASIBLE, cp_model.OPTIMAL):
        return None
    solution = {"starts": [[solver.value(start) for start in row] for row in starts]}
    audit = check(typed, solution)
    if not audit.feasible:
        raise RuntimeError(f"CP-SAT returned an invalid schedule: {audit.reason}")
    return solution


if __name__ == "__main__":
    try:
        response = {"solution": _solve(*json.load(sys.stdin))}
    except ValueError as error:
        response = {"error": str(error)}
    print(json.dumps(response, allow_nan=False))
