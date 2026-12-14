"""Seeded qualification for the workload balancing and weighted tardiness APIs.

Build debug and release schedule-cli binaries and install the matching wheel.
Pass --external to also check the small-instance oracles against CP-SAT.
"""
import argparse
from dataclasses import asdict
from itertools import combinations_with_replacement, permutations, product
import json
import math
from pathlib import Path
from random import Random
import subprocess

import scheduling_craft as sc


MODELS = ("load_balance", "weighted_tardiness")


def close(a, b):
    return a is b if a is None or b is None else math.isclose(a, b, rel_tol=1e-11, abs_tol=1e-11)


def balance_objective(loads):
    mean = sum(loads) / len(loads)
    return math.sqrt(sum((x / mean - 1) ** 2 for x in loads)) if mean else 0.0


def balance_oracle(problem):
    durations = problem.processing_times
    best = None
    for assignment in product(range(problem.machines), repeat=len(durations)):
        loads = [0] * problem.machines
        for machine, duration in zip(assignment, durations):
            loads[machine] += duration
        square = sum(x * x for x in loads)
        if best is None or square < best[0]:
            best = (square, loads)
    return balance_objective(best[1])


def tardiness_row(problem, row):
    finish = cost = 0
    for j in row:
        job = problem.jobs[j]
        finish += job["processing_time"]
        cost += job["weight"] * max(0, finish - job["due_date"])
    return cost if finish <= problem.horizon else None


def tardiness_oracle(problem):
    n = len(problem.jobs)
    cuts = list(combinations_with_replacement(range(n + 1), problem.machines - 1))
    best = None
    for order in permutations(range(n)):
        for cut in cuts:
            bounds = (0, *cut, n)
            cost = 0
            for start, end in zip(bounds, bounds[1:]):
                row = tardiness_row(problem, order[start:end])
                if row is None:
                    break
                cost += row
            else:
                best = cost if best is None else min(cost, best)
    return best


def inspect(problem, solution):
    if solution is None:
        return None
    if problem.model == "load_balance":
        rows = solution["assignment"]
        assert len(rows) == problem.machines
        assert sorted(j for row in rows for j in row) == list(range(len(problem.processing_times)))
        return balance_objective([sum(problem.processing_times[j] for j in row) for row in rows])

    rows = solution["schedule"]
    assert len(rows) == problem.machines
    assert sorted(case["job"] for row in rows for case in row) == list(range(len(problem.jobs)))
    cost = 0
    for row in rows:
        end = 0
        for case in row:
            job = problem.jobs[case["job"]]
            if case["start_time"] < end:
                return None
            end = case["start_time"] + job["processing_time"]
            if end > problem.horizon:
                return None
            cost += job["weight"] * max(0, end - job["due_date"])
    return cost


def external(problem):
    from ortools.sat.python import cp_model

    model = cp_model.CpModel()
    if problem.model == "load_balance":
        durations = problem.processing_times
        total = sum(durations)
        assignments = [[model.new_bool_var(f"x{j}_{m}") for m in range(problem.machines)]
                       for j in range(len(durations))]
        for row in assignments:
            model.add_exactly_one(row)
        loads, squares = [], []
        for m in range(problem.machines):
            load = model.new_int_var(0, total, f"load{m}")
            model.add(load == sum(t * assignments[j][m] for j, t in enumerate(durations)))
            square = model.new_int_var(0, total ** 2, f"square{m}")
            model.add_multiplication_equality(square, (load, load))
            if loads:
                model.add(loads[-1] <= load)
            loads.append(load)
            squares.append(square)
        model.minimize(sum(squares))
    else:
        intervals = [[] for _ in range(problem.machines)]
        terms = []
        for j, job in enumerate(problem.jobs):
            start = model.new_int_var(0, problem.horizon, f"start{j}")
            end = model.new_int_var(0, problem.horizon, f"end{j}")
            model.add(end == start + job["processing_time"])
            choices = []
            for m in range(problem.machines):
                chosen = model.new_bool_var(f"x{j}_{m}")
                choices.append(chosen)
                intervals[m].append(model.new_optional_interval_var(
                    start, job["processing_time"], end, chosen, f"job{j}_{m}"))
            model.add_exactly_one(choices)
            late = model.new_int_var(0, max(0, problem.horizon - job["due_date"]), f"late{j}")
            model.add_max_equality(late, [0, end - job["due_date"]])
            terms.append(late * job["weight"])
        for row in intervals:
            model.add_no_overlap(row)
        model.minimize(sum(terms))
    solver = cp_model.CpSolver()
    solver.parameters.num_search_workers = 1
    solver.parameters.random_seed = 41
    solver.parameters.max_time_in_seconds = 5.0
    status = solver.solve(model)
    if status == cp_model.INFEASIBLE:
        return None
    assert status == cp_model.OPTIMAL, solver.status_name(status)
    if problem.model == "load_balance":
        return balance_objective([solver.value(x) for x in loads])
    return solver.objective_value


def cli(binary, problem, action, limits, solution=None):
    request = json.dumps({"problem": asdict(problem), "solution": solution})
    call = subprocess.run(
        [str(binary), problem.model, action, str(limits.seconds), str(limits.seed),
         str(limits.max_moves)], input=request, capture_output=True, text=True, timeout=12)
    return json.loads(call.stdout) if call.returncode == 0 else None


def make_problem(model, rng, small=True):
    n = rng.randrange(1, 7) if small else rng.randrange(16, 26)
    m = rng.randrange(1, 4) if small else rng.randrange(3, 6)
    durations = [rng.randint(1, 18) for _ in range(n)]
    if model == "load_balance":
        return sc.parallel.LoadBalance(durations, m)
    jobs = [
        {"processing_time": t, "weight": rng.randrange(9), "due_date": rng.randrange(-5, 35)}
        for t in durations
    ]
    # Each small instance has a feasible packing. The tighter horizon yields
    # invalid relocation candidates that exercise the feasibility checker.
    horizon = max(sum(durations[i::m]) for i in range(m)) + rng.randrange(4)
    return sc.parallel.WeightedTardiness(jobs, m, horizon)


def differential(problem, binaries, limits):
    wheel = sc.solve(problem, limits=limits)
    native = [cli(binary, problem, "solve", limits) for binary in binaries]
    assert all(result is not None for result in native)
    for result in native:
        assert (result["status"], result["solution"], result["stats"]["moves"],
                result["stats"]["trace_hash"], result["stats"]["trace_count"]) == (
                    wheel.status, wheel.solution, wheel.stats.moves, wheel.stats.trace_hash,
                    wheel.stats.trace_count)
        assert close(result["objective"], wheel.objective)
    if wheel.solution is not None:
        score = inspect(problem, wheel.solution)
        assert score is not None and close(score, wheel.objective)
        for binary in binaries:
            report = cli(binary, problem, "check", limits, wheel.solution)
            assert report["feasible"] and close(score, report["objective"])
    return wheel


def pack(problem, rows):
    if problem.model == "load_balance":
        return {"assignment": [row.copy() for row in rows]}
    result = []
    for row in rows:
        start = 0
        result.append([])
        for j in row:
            result[-1].append({"job": j, "start_time": start})
            start += problem.jobs[j]["processing_time"]
    return {"schedule": result}


def move_undo(problem, solution, rng, count):
    load_balance = problem.model == "load_balance"
    rows = [row.copy() for row in solution["assignment"]] if load_balance else [
        [entry["job"] for entry in row] for row in solution["schedule"]]
    if load_balance:
        score_row = lambda row: sum(problem.processing_times[j] for j in row)
    else:
        score_row = lambda row: tardiness_row(problem, row)
    start = pack(problem, rows)
    scores = [score_row(row) for row in rows]
    original = inspect(problem, start)
    invalid = 0
    for _ in range(count):
        a = rng.choice([i for i, row in enumerate(rows) if row])
        b = rng.randrange(len(rows))
        i = rng.randrange(len(rows[a]))
        first = rows[a].pop(i)
        k = rng.randrange(len(rows[b]) + 1)
        rows[b].insert(k, first)
        changed = scores.copy()
        for r in {a, b}:
            changed[r] = score_row(rows[r])
        predicted = (balance_objective(changed) if load_balance else
                     None if None in changed else sum(changed))
        witness = pack(problem, rows)
        checked = sc.check(problem, witness)
        assert checked.feasible == (predicted is not None)
        assert close(predicted, checked.objective) and close(predicted, inspect(problem, witness))
        invalid += not checked.feasible

        rows[a].insert(i, rows[b].pop(k))
        recovered = pack(problem, rows)
        assert recovered == start
        checked = sc.check(problem, recovered)
        assert checked.feasible and close(checked.objective, original)
    return invalid


def controls(binaries, limits, use_external):
    bad = [
        sc.parallel.LoadBalance([1], 0),
        sc.parallel.LoadBalance([1, 0], 2),
        sc.parallel.LoadBalance([2**64 - 1, 1], 2),
        sc.parallel.WeightedTardiness([{"processing_time": 0, "weight": 2, "due_date": 0}], 1, 5),
        sc.parallel.WeightedTardiness([{"processing_time": 2, "weight": 2, "due_date": 0}], 0, 5),
    ]
    malformed = [
        (sc.parallel.LoadBalance([1, 2], 2), {"assignment": [[0, 0], [1]]}),
        (sc.parallel.WeightedTardiness([{"processing_time": 2, "weight": 2, "due_date": 0}],
                                       1, 5), {"schedule": [[{"job": 0, "start_time": 4}]]}),
    ]
    infeasible = [
        sc.parallel.WeightedTardiness([{"processing_time": 7, "weight": 2, "due_date": 3}],
                                       2, 6),
        sc.parallel.WeightedTardiness([{"processing_time": 4, "weight": 2, "due_date": 3}] * 3,
                                       2, 6),
    ]
    for problem in bad:
        try:
            sc.validate(problem)
        except ValueError:
            pass
        else:
            raise AssertionError("accepted malformed problem")
        assert all(cli(binary, problem, "validate", limits) is None for binary in binaries)
    for problem, solution in malformed:
        assert not sc.check(problem, solution).feasible
        assert all(not cli(binary, problem, "check", limits, solution)["feasible"] for binary in binaries)
    for problem in infeasible:
        assert tardiness_oracle(problem) is None
        assert differential(problem, binaries, limits).status == "no_incumbent"
        if use_external:
            assert external(problem) is None
    return {"malformed_problems": len(bad), "invalid_solutions": len(malformed),
            "proven_infeasible_controls": len(infeasible)}


def run(binaries, seed, use_external):
    rng = Random(seed)
    limits = sc.Limits(seconds=5, max_moves=200_000, seed=seed)
    stress_limits = sc.Limits(seconds=5, max_moves=4_000, seed=seed)
    report = {"wheel_version": sc.__version__, "seed": seed, "moves_per_tiny": limits.max_moves,
              "moves_per_stress": stress_limits.max_moves, "external": "CP-SAT" if use_external else None,
              "models": {}, "controls": controls(binaries, limits, use_external)}
    for model in MODELS:
        stats = {"tiny": 120, "expected_feasible": 120, "stress": 20, "stress_incumbents": 0,
                 "exact_hits": 0, "gaps": [], "move_undo_checks": 10_000,
                 "infeasible_moves": 0, "external_optima": 0}
        for i in range(stats["tiny"]):
            problem = make_problem(model, rng)
            oracle = (balance_oracle(problem) if model == "load_balance" else tardiness_oracle(problem))
            assert oracle is not None
            if use_external:
                assert close(external(problem), oracle)
                stats["external_optima"] += 1
            result = differential(problem, binaries, limits)
            assert result.solution is not None
            assert result.objective >= oracle or close(result.objective, oracle)
            if close(result.objective, oracle):
                stats["exact_hits"] += 1
            else:
                stats["gaps"].append({"case": i, "native": result.objective, "oracle": oracle})
            if i < 100:
                stats["infeasible_moves"] += move_undo(problem, result.solution, rng, 100)
        for _ in range(stats["stress"]):
            result = differential(make_problem(model, rng, small=False), binaries, stress_limits)
            stats["stress_incumbents"] += result.solution is not None
        report["models"][model] = stats
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--debug-cli", type=Path, required=True)
    parser.add_argument("--release-cli", type=Path, required=True)
    parser.add_argument("--external", action="store_true")
    parser.add_argument("--seed", type=int, default=41)
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    binaries = (args.debug_cli.resolve(), args.release_cli.resolve())
    report = run(binaries, args.seed, args.external)
    text = json.dumps(report, indent=2) + "\n"
    if args.output is not None:
        args.output.write_text(text)
    print(text, end="")


if __name__ == "__main__":
    main()
