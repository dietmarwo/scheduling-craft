"""Run the S3 controls in backend-specific isolated interpreters."""
import argparse
import hashlib
import importlib
import json
import os
import sys
from dataclasses import asdict
from importlib.metadata import version
from math import isclose
from pathlib import Path
from random import Random
from time import perf_counter

import scheduling_craft as sc

from . import line_control, project_control, roster_control


GROUPS = {
    "project": ("native", "pyjobshop"),
    "roster": ("native", "cp_repair"),
    "line": ("native", "didp"),
    "duty": ("native", "highs", "handoff", "scip_pool"),
    "duty_cp": ("cp_pool",),
}


def checked(problem, solution, claim=None):
    if solution is None:
        if claim is not None:
            raise AssertionError("reported objective without a witness")
        return None
    result = sc.check(problem, solution)
    if not result.feasible or (claim is not None and not isclose(
        result.objective, claim, rel_tol=0, abs_tol=1e-6
    )):
        raise AssertionError((result, claim))
    return result.objective


def setup(group, screen):
    backends = {}
    if group in ("project", "roster", "duty_cp"):
        from ortools.sat.python import cp_model
        backends["cp"] = cp_model
    if group == "project":
        import pyjobshop
        backends["pyjobshop"] = pyjobshop
    if group == "line":
        import didppy
        backends["didp"] = didppy
    if group in ("duty", "duty_cp"):
        if screen is None:
            raise ValueError("--screen must name the directory containing probe.py")
        sys.path.insert(0, str(screen.resolve()))
        probe = importlib.import_module("probe")
        sys.path.pop(0)
        backends["probe"] = probe
        if group == "duty":
            import highspy
            import numpy
            import pyscipopt
            from scheduling_craft import duty_mip

            probe.scip = pyscipopt
            backends["highs"] = duty_mip
        else:
            probe.cp = backends["cp"]
    return backends


def inputs(group, seed, backends):
    if group == "project":
        return project_control.case(seed), {}
    if group == "line":
        return line_control.case(seed), {}
    if group == "roster":
        problem, certified = roster_control.case(seed)
        t = perf_counter()
        start = sc.construct(problem, limits=sc.Limits(seconds=.10, workers=1, seed=41))
        wall = perf_counter() - t
        initial = certified if start.solution is None else start.solution
        value = checked(problem, initial, start.objective)
        first = seed % (len(problem.demand) - 2)
        rows = initial["assignments"]
        nurses = sorted(range(len(rows)), key=lambda i: (
            -roster_control.row_penalty(problem, problem.nurses[i], rows[i]), i
        ))[:4]
        return problem, dict(initial=initial, initial_objective=value, nurses=nurses,
                             first=first, stop=first + 3, construct_elapsed_s=wall,
                             generated_fallback=start.solution is None)
    return backends["probe"].case("duty", seed), {}


def run_arm(problem, method, seconds, extra, backends):
    t = perf_counter()
    end = t + seconds
    info = {}
    claim = None
    if method == "native":
        limits = sc.Limits(seconds=seconds, workers=1, seed=41)
        if "initial" in extra:
            result = sc.improve(problem, extra["initial"], limits=limits)
        else:
            result = sc.solve(problem, limits=limits)
        solution, claim = result.solution, result.objective
        info.update(status=result.status, stop_reason=result.stop_reason)
    elif method == "pyjobshop":
        solution, info = project_control.pyjobshop(problem, end)
    elif method == "cp_repair":
        solution, info = roster_control.repair(
            problem, extra["initial"], extra["nurses"], extra["first"], extra["stop"], end
        )
    elif method == "didp":
        solution, info = line_control.didp(problem, end)
        claim = info.get("external_objective")
    elif method == "highs":
        data = asdict(problem)
        solution = backends["highs"].solve(data, max(0, end - perf_counter()), seed=41)
    elif method == "handoff":
        result = sc.solve(problem, limits=sc.Limits(seconds=seconds * .25, workers=1, seed=41))
        native_elapsed = perf_counter() - t
        checked(problem, result.solution, result.objective)
        data = asdict(problem)
        remaining = max(0, end - perf_counter())
        solution = backends["highs"].solve(data, remaining, initial=result.solution, seed=41)
        info.update(native_elapsed_s=native_elapsed, native_objective=result.objective,
                    master_allowance_s=remaining)
    else:
        solution, claim = getattr(backends["probe"], method)(problem, end)
    wall = perf_counter() - t
    objective = checked(problem, solution, claim)
    if method == "pyjobshop" and solution is not None:
        baseline = project_control.critical_paths(problem)
        critical_flow = sum(value - p["release"] for value, p in zip(baseline, problem.projects))
        recomputed = (objective + critical_flow) * (project_control.horizon(problem) + 1)
        recomputed += solution["makespan"]
        if recomputed != info["external_objective"]:
            raise AssertionError((recomputed, info))
    return dict(elapsed_s=wall, objective=objective, solution=solution, **info)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("group", choices=GROUPS)
    parser.add_argument("--first", type=int, required=True)
    parser.add_argument("--count", type=int, required=True)
    parser.add_argument("--seconds", type=float, required=True)
    parser.add_argument("--screen", type=Path)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    backends = setup(args.group, args.screen)
    packages = {
        "project": ["ortools", "pyjobshop"], "roster": ["ortools"], "line": ["didppy"],
        "duty": ["highspy", "pyscipopt"], "duty_cp": ["ortools"],
    }
    pins = {name: version(name) for name in ["scheduling-craft", *packages[args.group]]}
    with args.output.open("w") as output:
        for seed in range(args.first, args.first + args.count):
            problem, extra = inputs(args.group, seed, backends)
            sha256 = hashlib.sha256(json.dumps(asdict(problem), sort_keys=True).encode()).hexdigest()
            methods = list(GROUPS[args.group])
            Random(seed + 42).shuffle(methods)
            for method in methods:
                row = run_arm(problem, method, args.seconds, extra, backends)
                record = dict(group=args.group, method=method, seed=seed, seconds=args.seconds,
                              sha256=sha256, affinity=sorted(os.sched_getaffinity(0)), pins=pins,
                              **row, **extra)
                print(json.dumps(record, allow_nan=False), file=output, flush=True)


if __name__ == "__main__":
    main()
