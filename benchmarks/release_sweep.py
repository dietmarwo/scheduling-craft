"""Audited, paired-budget scheduling sweep, one installed wheel per interpreter.

Run as python -m benchmarks.release_sweep from the repository root. Each
budget starts a new search. A task's completed status alone is not proof of
optimality. The output is JSON Lines, one record per call.
"""

import argparse
from dataclasses import asdict
import hashlib
import json
from math import isclose, isfinite
from time import perf_counter

import scheduling_craft as sc

from .s3_controls import line_control
from .s3_controls.campaign import CONTROLS
from .synthetic import cases


def generated(seed):
    """Use one seeded instance per supported model, in registry order."""
    instances = {p.model: p for p in cases(seed)}
    instances.update({key: c.generate(seed) for key, c in CONTROLS.items()})
    instances["line_balance"] = line_control.case(seed)
    if set(instances) != set(sc.capabilities()):
        raise ValueError("Generator registry and wheel capabilities differ")
    return {key: instances[key] for key in sc.capabilities()}


def digest(value):
    encoded = json.dumps(value, sort_keys=True, allow_nan=False).encode()
    return hashlib.sha256(encoded).hexdigest()


def audit(problem, result):
    if result.solution is None:
        if result.objective is not None:
            raise ValueError("Claim without a witness")
        return None
    checked = sc.check(problem, result.solution)
    if (not checked.feasible or checked.objective is None or not isfinite(checked.objective)
            or result.objective is None or not isclose(checked.objective, result.objective,
                                                       abs_tol=1e-6, rel_tol=0)):
        raise ValueError(f"{problem.model} invalid result {checked}")
    return checked.objective


def sweep(problem, limits, label, source_seed, initial=None):
    """Report solver wall time separately from independent post-check time."""
    start_value = None
    if initial is not None:
        check = sc.check(problem, initial)
        if not check.feasible or check.objective is None or not isfinite(check.objective):
            raise ValueError("Invalid starting schedule")
        start_value = check.objective
    start = perf_counter()
    if initial is None:
        result = sc.solve(problem, limits=limits)
    else:
        result = sc.improve(problem, initial, limits=limits)
    elapsed = perf_counter() - start
    objective = audit(problem, result)
    direction = -1 if problem.model == "tree_profit" else 1
    if start_value is not None and (objective is None
                                    or direction * (objective - start_value) > 1e-6):
        raise ValueError("Checked warm start was lost or degraded")
    if limits.max_moves is not None and result.stats.moves > limits.max_moves * limits.workers:
        raise ValueError("Search exceeded its work allowance")
    return {
        "label": label, "version": sc.__version__, "model": problem.model,
        "generator_seed": source_seed, "case": digest(asdict(problem)),
        "limits": asdict(limits), "status": result.status, "stop": result.stop_reason,
        "objective": objective, "start_value": start_value, "wall": elapsed,
        "late": elapsed > limits.seconds, "stats": asdict(result.stats),
        "witness": digest(result.solution) if result.solution is not None else None,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--label", required=True)
    parser.add_argument("--seed", type=int, default=121)
    parser.add_argument("--solver-seed", type=int, default=41)
    parser.add_argument("--workers", type=int, choices=(1, 2), default=1)
    parser.add_argument("--models", nargs="+", choices=sc.capabilities())
    parser.add_argument("--seconds", type=float, nargs="+",
                        default=[0.2, 1, 5, 10, 30, 60, 120, 300])
    parser.add_argument("--max-moves", type=int)
    args = parser.parse_args()
    problems = generated(args.seed)
    for model in args.models or problems:
        for seconds in args.seconds:
            limits = sc.Limits(seconds=seconds, seed=args.solver_seed,
                               max_moves=args.max_moves, workers=args.workers)
            row = sweep(problems[model], limits, args.label, args.seed)
            print(json.dumps(row, sort_keys=True, allow_nan=False), flush=True)


if __name__ == "__main__":
    main()
