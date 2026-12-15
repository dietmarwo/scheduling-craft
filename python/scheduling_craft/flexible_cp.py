"""Experimental OR-Tools control for nonpreemptive flexible-shop makespan."""

from dataclasses import asdict
import importlib.util
from itertools import pairwise
import json
import math
import subprocess
import sys
from time import monotonic

from . import check, shop, validate


def solve(problem: shop.Flexible, seconds: float, *, seed: int = 41) -> dict | None:
    """Return a checked witness, or None if the deadline expires without one.

    Requires the optional cp extra. The elapsed allowance includes importing
    OR-Tools, constructing the model, and solving in a fresh interpreter.
    """
    return _run(problem, seconds, seed, None)


def repair(
    problem: shop.Flexible,
    incumbent: dict,
    released: list[tuple[int, int]],
    seconds: float,
    *,
    seed: int = 41,
) -> dict:
    """Reoptimize selected (job, operation) pairs and retain a checked incumbent.

    Every other operation keeps its machine and its order relative to other
    fixed operations on that machine. All start times can still change.
    """
    _validate(problem)
    audit = check(problem, incumbent)
    if not audit.feasible:
        raise ValueError(f"invalid flexible incumbent: {audit.reason}")
    region = set()
    for job, operation in released:
        if (type(job) is not int or type(operation) is not int
                or not 0 <= job < len(problem.jobs)
                or not 0 <= operation < len(problem.jobs[job])):
            raise ValueError("released operation is outside the problem")
        region.add((job, operation))
    neighborhood = {"incumbent": incumbent, "released": sorted(region)}
    answer = _run(problem, seconds, seed, neighborhood)
    if answer is None:
        return incumbent
    if check(problem, answer).objective > audit.objective:
        raise RuntimeError("CP-SAT repair exceeded the incumbent makespan")
    return answer


def _validate(problem):
    if not isinstance(problem, shop.Flexible) or problem.preemption_allowed:
        raise ValueError("the flexible CP-SAT control requires a nonpreemptive Flexible problem")
    validate(problem)


def _run(problem, seconds, seed, neighborhood):
    start = monotonic()
    _validate(problem)
    if type(seconds) not in (int, float) or not math.isfinite(seconds) or seconds < 0:
        raise ValueError("seconds must be finite and nonnegative")
    if type(seed) is not int or not 0 <= seed < 2**31:
        raise ValueError("seed must be an integer in [0, 2**31)")
    deadline = start + seconds
    if deadline <= monotonic():
        return None
    if importlib.util.find_spec("ortools") is None:
        raise ImportError("install the cp extra to use the flexible CP-SAT control")
    inputs = json.dumps([asdict(problem), deadline, seed, neighborhood], allow_nan=False)
    remaining = deadline - monotonic()
    if remaining <= 0:
        return None
    try:
        child = subprocess.run(
            [sys.executable, "-m", "scheduling_craft.flexible_cp"],
            input=inputs,
            capture_output=True,
            text=True,
            timeout=remaining + 0.25,
        )
    except subprocess.TimeoutExpired:
        return None
    if child.returncode:
        raise RuntimeError(f"flexible CP-SAT worker failed: {child.stderr[-1000:]}")
    response = json.loads(child.stdout)
    if "error" in response:
        raise ValueError(response["error"])
    answer, claimed = response["solution"], response["objective"]
    if answer is not None:
        audit = check(problem, answer)
        if not audit.feasible or audit.objective != claimed:
            raise RuntimeError("CP-SAT returned an invalid flexible solution")
    return answer


def _build(
    problem,
    *,
    tight_windows=True,
    processing=False,
    linked_presence=False,
    job_spans=False,
    machine_load=False,
    ordered_choices=False,
    neighborhood=None,
    upper_bound=None,
):
    from ortools.sat.python import cp_model

    model = cp_model.CpModel()
    minimums = [[min(a["duration"] for a in op["alternatives"]) for op in job]
                for job in problem.jobs]
    total_minimum = sum(map(sum, minimums))
    horizon = total_minimum if tight_windows else sum(
        max(a["duration"] for a in op["alternatives"])
        for job in problem.jobs for op in job
    )
    if upper_bound is not None:
        horizon = min(horizon, upper_bound)
    if neighborhood is not None:
        incumbent = neighborhood["incumbent"]["jobs"]
        released = {tuple(key) for key in neighborhood["released"]}
        horizon = max(p["fragments"][0]["end"] for job in incumbent for p in job)

    calendars = [[] for _ in range(problem.machine_count)]
    loads = [[] for _ in calendars]
    fixed_order = [[] for _ in calendars]
    rows = []
    decisions = []
    completions = []
    for job_index, (job, minimum) in enumerate(zip(problem.jobs, minimums)):
        prefix = 0
        suffix = sum(minimum)
        previous = 0
        row = []
        if job_spans:
            job_start = model.new_int_var(0, horizon, "")
            job_length = model.new_int_var(suffix, horizon, "")
            job_end = model.new_int_var(suffix, horizon, "")
            model.new_interval_var(job_start, job_length, job_end, "")
        for op_index, (op, fastest) in enumerate(zip(job, minimum)):
            alternatives = op["alternatives"]
            suffix -= fastest
            start = model.new_int_var(
                prefix if tight_windows else 0,
                horizon - suffix - fastest if tight_windows else horizon,
                "",
            )
            end = model.new_int_var(
                prefix + fastest if tight_windows else 0,
                horizon - suffix if tight_windows else horizon,
                "",
            )
            model.add(start >= previous)
            if processing:
                domain = cp_model.Domain.from_values([a["duration"] for a in alternatives])
                duration = model.new_int_var_from_domain(domain, "")
                model.new_interval_var(start, duration, end, "")
            selected = []
            for a in alternatives:
                machine, length = a["machine"], a["duration"]
                mode = model.new_bool_var("")
                present = model.new_bool_var("") if linked_presence else mode
                if linked_presence:
                    model.add(present == mode)
                if processing:
                    model.add(duration == length).only_enforce_if(mode)
                calendars[machine].append(model.new_optional_interval_var(
                    start, duration if processing else length, end, present, ""
                ))
                loads[machine].append(length * mode)
                selected.append((machine, mode))
                decisions.append((length, mode))

            model.add_exactly_one(mode for _, mode in selected)
            if neighborhood is not None and (job_index, op_index) not in released:
                assignment = incumbent[job_index][op_index]
                machine = assignment["machine"]
                model.add(dict(selected)[machine] == 1)
                fixed_order[machine].append((assignment["fragments"][0]["start"], start, end))
            row.append((start, end, selected))
            previous = end
            prefix += fastest
        if job_spans:
            model.add(job_start == row[0][0])
            model.add(job_end == previous)
            previous = job_end
        rows.append(row)
        completions.append(previous)

    for intervals in calendars:
        model.add_no_overlap(intervals)
    for order in fixed_order:
        for (_, _, end), (_, start, _) in pairwise(sorted(order, key=lambda item: item[0])):
            model.add(end <= start)
    lb = 0
    if tight_windows:
        machines = problem.machine_count
        lb = max(max(map(sum, minimums)), (total_minimum + machines - 1) // machines)
    makespan = model.new_int_var(lb, horizon, "")
    model.add_max_equality(makespan, completions)
    if machine_load:
        for load in loads:
            model.add(sum(load) <= makespan)
    if ordered_choices:
        ordering = [var for _, var in sorted(decisions, key=lambda item: item[0])]
        model.add_decision_strategy(ordering, cp_model.CHOOSE_FIRST, cp_model.SELECT_MAX_VALUE)
    model.minimize(makespan)
    return model, rows


def _extract(solver, rows):
    return [
        [
            {
                "machine": next(k for k, mode in modes if solver.value(mode)),
                "fragments": [{"start": solver.value(start), "end": solver.value(end)}],
            }
            for start, end, modes in row
        ]
        for row in rows
    ]


def _hint(model, rows, solution):
    for job, placements in zip(rows, solution["jobs"]):
        for (start, end, modes), placement in zip(job, placements):
            fragment = placement["fragments"][0]
            model.add_hint(start, fragment["start"])
            model.add_hint(end, fragment["end"])
            for machine, mode in modes:
                model.add_hint(mode, machine == placement["machine"])


def _worker(data, deadline, seed, neighborhood):
    from ortools.sat.python import cp_model

    problem = shop.Flexible(**data)
    _validate(problem)
    answer = {"solution": None, "objective": None}
    if deadline <= monotonic():
        return answer
    # Prefer shorter modes in the first search phase. CP-SAT completes the
    # partial decision strategy with its built-in selection for start times.
    model, rows = _build(problem, tight_windows=False, ordered_choices=True, neighborhood=neighborhood)
    solver = cp_model.CpSolver()
    solver.parameters.num_workers = 1
    solver.parameters.random_seed = seed
    solver.parameters.search_branching = cp_model.FIXED_SEARCH
    solver.parameters.max_time_in_seconds = max(0, deadline - monotonic())
    status = solver.solve(model)
    if status == cp_model.MODEL_INVALID:
        raise ValueError(model.validate() or "CP-SAT rejected the flexible model")
    if status in (cp_model.FEASIBLE, cp_model.OPTIMAL):
        answer = {"solution": {"jobs": _extract(solver, rows)}, "objective": solver.objective_value}
    return answer


if __name__ == "__main__":
    try:
        response = _worker(*json.load(sys.stdin))
    except ValueError as error:
        response = {"error": str(error)}
    print(json.dumps(response, allow_nan=False))
