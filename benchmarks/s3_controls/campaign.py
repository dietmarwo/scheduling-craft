"""Replay paired single-CPU scheduling controls from fresh generated seeds."""

import argparse
from collections import Counter
from dataclasses import asdict, dataclass
from hashlib import sha256
from importlib import import_module
from importlib.metadata import version
import json
from math import isclose, isfinite
import os
from pathlib import Path
from random import Random
from statistics import mean
from time import perf_counter
from typing import Callable

import scheduling_craft as sc

from . import (
    campaign_energy, campaign_project, campaign_roster, campaign_scenario,
    campaign_shop, campaign_sparse, campaign_terminal, campaign_transit,
)


@dataclass(frozen=True)
class Control:
    generate: Callable
    formulate: Callable
    inspect: Callable
    backend: str = "cp_sat"
    scope: str = "matched"
    maximize: bool = False


MODULES = [
    campaign_transit, campaign_terminal, campaign_sparse, campaign_shop,
    campaign_energy, campaign_project, campaign_roster, campaign_scenario,
]
CONTROLS = {name: Control(*config) for module in MODULES for name, config in module.MODELS.items()}


def cp_sat(formulate, problem, start, seconds):
    from ortools.sat.python import cp_model

    class Improvements(cp_model.CpSolverSolutionCallback):
        def __init__(self):
            super().__init__()
            self.last = None
            self.best = None

        def on_solution_callback(self):
            value = self.objective_value
            if self.best is None or value < self.best:
                self.last = perf_counter() - start
                self.best = value

    model, decode, scale = formulate(problem, cp_model)
    solver = cp_model.CpSolver()
    solver.parameters.num_search_workers = 1
    solver.parameters.random_seed = 41
    solver.parameters.max_time_in_seconds = max(0.0, seconds - (perf_counter() - start))
    callback = Improvements()
    status = solver.solve(model, callback)
    has_solution = status in (cp_model.OPTIMAL, cp_model.FEASIBLE)
    reasons = {
        cp_model.OPTIMAL: "proved", cp_model.FEASIBLE: "time",
        cp_model.INFEASIBLE: "infeasible", cp_model.UNKNOWN: "time",
    }
    if status not in reasons:
        raise AssertionError(solver.response_stats())
    return dict(
        solution=decode(solver) if has_solution else None,
        objective=solver.objective_value / scale if has_solution else None,
        status=solver.status_name(status),
        stop_reason=reasons[status],
        last_improvement_s=callback.last,
        best_bound=solver.best_objective_bound / scale,
    )


def checked_objective(control, problem, row):
    solution, claim = row["solution"], row["objective"]
    if solution is None:
        if claim is not None:
            raise AssertionError(("objective without a witness", row))
        return None
    audit = sc.check(problem, solution)
    if not audit.feasible:
        raise AssertionError((problem, audit, row))
    independent = control.inspect(problem, solution)
    if not isclose(independent, audit.objective, abs_tol=1e-6, rel_tol=1e-8):
        raise AssertionError((problem, audit, independent, row))
    if claim is not None and not isclose(independent, claim, abs_tol=1e-6, rel_tol=1e-8):
        raise AssertionError((problem, independent, row))
    return independent


def problem_digest(problem):
    return sha256(json.dumps(asdict(problem), sort_keys=True).encode()).hexdigest()


def run_arm(control, problem, arm, seconds, max_moves):
    start = perf_counter()
    if arm == "native":
        result = sc.solve(problem, limits=sc.Limits(seconds=seconds, workers=1, seed=41,
                                                    max_moves=max_moves))
        row = dict(solution=result.solution, objective=result.objective, stats=asdict(result.stats),
                   status=result.status, stop_reason=result.stop_reason, last_improvement_s=None)
    elif arm in ("cp_sat", "pyjobshop"):
        row = cp_sat(control.formulate, problem, start, seconds)
    else:
        row = control.formulate(problem, start, seconds)
    row["elapsed_s"] = perf_counter() - start
    objective = checked_objective(control, problem, row)
    if objective is not None:
        row.update(objective=objective, native_check=True, independent_check=True)
        if arm == "native":
            # 0.1.0 exposes the first incumbent and count, without a last timestamp.
            stats = row["stats"]
            if stats["improvements"] == 0:
                row["last_improvement_s"] = stats["first_feasible_seconds"]
            row["last_improvement_upper_s"] = row["elapsed_s"]
    return row


def replay(args):
    cpu = sorted(os.sched_getaffinity(0))
    if len(cpu) != 1:
        raise SystemExit("Pin the interpreter to exactly one CPU with taskset")
    models = args.models
    if args.count <= 0 or any(not isfinite(x) or x <= 0 for x in args.seconds):
        raise SystemExit("Use positive case counts and finite positive budgets")
    if len({CONTROLS[name].backend for name in models}) != 1:
        raise SystemExit("Run one backend per process to isolate the solver libraries")
    args.output.parent.mkdir(parents=True, exist_ok=True)
    saved = read_records([args.output]) if args.output.exists() else {}
    if any(row["affinity"] != cpu for row in saved.values()):
        raise SystemExit("Resume on the original CPU or choose a new output file")
    with args.output.open("a") as output:
        for name in models:
            control = CONTROLS[name]
            package = {
                "cp_sat": "ortools", "cp_sat_balance": "ortools",
                "pyjobshop": "pyjobshop", "highs": "highspy",
            }[control.backend]
            if package in ("ortools", "pyjobshop"):
                import_module("ortools.sat.python.cp_model")
            if package == "pyjobshop":
                import_module("pyjobshop.solvers.ortools")
            if package == "highspy":
                import_module("highspy")
                import_module("numpy")
            pins = {pin: version(pin) for pin in ("scheduling-craft", package)}
            for seconds in args.seconds:
                for seed in range(args.first, args.first + args.count):
                    problem = control.generate(seed)
                    digest = problem_digest(problem)
                    methods = ["native", control.backend]
                    Random(seed).shuffle(methods)
                    for arm in methods:
                        key = (name, seconds, seed, arm)
                        if key in saved:
                            row = saved[key]
                            if (row["sha256"], row["max_moves"], row["pins"]) != (
                                    digest, args.max_moves, pins):
                                raise SystemExit(f"Cannot resume with changed inputs or versions {key}")
                            continue
                        row = run_arm(control, problem, arm, seconds, args.max_moves)
                        record = dict(model=name, arm=arm, backend=control.backend, seed=seed,
                                      seconds=seconds, affinity=cpu, pins=pins, max_moves=args.max_moves,
                                      sha256=digest, scope=control.scope, maximize=control.maximize, **row)
                        print(json.dumps(record, allow_nan=False), file=output, flush=True)
                        saved[key] = record


def read_records(paths):
    records = {}
    for path in paths:
        for line in path.read_text().splitlines():
            row = json.loads(line)
            key = (row["model"], row["seconds"], row["seed"], row["arm"])
            if key in records:
                raise ValueError(f"duplicate record {key}")
            records[key] = row
    return records


def verify(paths):
    rows = read_records(paths)
    schedules = 0
    for (name, _, seed, _), row in rows.items():
        control = CONTROLS[name]
        problem = control.generate(seed)
        if row["sha256"] != problem_digest(problem):
            raise AssertionError(("generator digest mismatch", name, seed))
        if version("scheduling-craft") != row["pins"]["scheduling-craft"]:
            raise SystemExit("Use the same scheduling-craft version for validation")
        schedules += checked_objective(control, problem, row) is not None
    print(json.dumps(dict(records=len(rows), schedules=schedules, no_schedule=len(rows) - schedules)))


def summarize(paths):
    rows = read_records(paths)
    groups = sorted({(name, seconds) for name, seconds, _, _ in rows})
    for name, seconds in groups:
        group = {key[2:]: row for key, row in rows.items() if key[:2] == (name, seconds)}
        pairs = [row for (seed, arm), row in group.items() if arm == "native"
                 and (seed, row["backend"]) in group]
        wins = ties = losses = native_missing = external_missing = 0
        gaps = []
        for native in pairs:
            external = group[native["seed"], native["backend"]]
            if (external["sha256"], external["affinity"], external["pins"], external["max_moves"]) != (
                    native["sha256"], native["affinity"], native["pins"], native["max_moves"]):
                raise AssertionError((name, seconds, native["seed"]))
            a, b = native["objective"], external["objective"]
            native_missing += a is None
            external_missing += b is None
            if a is None or b is None:
                wins += b is None and a is not None
                losses += a is None and b is not None
                continue
            delta = (a - b) * (-1 if native["maximize"] else 1)
            tied = isclose(a, b, rel_tol=1e-8, abs_tol=1e-6)
            ties += tied
            wins += delta < 0 and not tied
            losses += delta > 0 and not tied
            gaps.append(0 if tied else delta / max(abs(b), 1))
        data = dict(model=name, seconds=seconds, paired=len(pairs),
                    unmatched_arms=len(group) - 2 * len(pairs), native_wins=wins,
                    ties=ties, native_losses=losses, native_missing=native_missing,
                    external_missing=external_missing, mean_native_gap_percent=100 * mean(gaps) if gaps else None)
        for arm in ("native", next(iter(group.values()))["backend"]):
            items = [row for (_, method), row in group.items() if method == arm]
            last = [row["last_improvement_s"] for row in items if row["last_improvement_s"] is not None]
            early = sum(
                (row["last_improvement_s"] if row["last_improvement_s"] is not None else
                 row.get("last_improvement_upper_s", float("inf"))) <= seconds / 10
                for row in items
            )
            data[arm] = dict(rows=len(items), stops=Counter(row["stop_reason"] for row in items),
                             last_improvement_count=len(last), mean_last_improvement_s=mean(last) if last else None,
                             first_tenth_upper_bound_count=early,
                             mean_elapsed_s=mean(row["elapsed_s"] for row in items) if items else None,
                             max_elapsed_s=max((row["elapsed_s"] for row in items), default=None))
        print(json.dumps(data, sort_keys=True))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    subparsers = parser.add_subparsers(required=True)
    run = subparsers.add_parser("run")
    run.add_argument("--models", nargs="+", choices=CONTROLS, required=True)
    run.add_argument("--seconds", nargs="+", type=float, default=[10, 60])
    run.add_argument("--first", type=int, default=78000)
    run.add_argument("--count", type=int, default=24)
    run.add_argument("--max-moves", type=int, default=1_000_000)
    run.add_argument("--output", type=Path, required=True)
    run.set_defaults(action=replay)
    table = subparsers.add_parser("summarize")
    table.add_argument("paths", nargs="+", type=Path)
    table.set_defaults(action=lambda args: summarize(args.paths))
    validation = subparsers.add_parser("verify")
    validation.add_argument("paths", nargs="+", type=Path)
    validation.set_defaults(action=lambda args: verify(args.paths))
    args = parser.parse_args()
    args.action(args)


if __name__ == "__main__":
    main()
