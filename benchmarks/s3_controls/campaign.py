"""Replay paired single-CPU scheduling controls from fresh generated seeds."""

import argparse
from collections import Counter
from dataclasses import asdict, dataclass
from hashlib import sha256
from importlib import import_module
from importlib.metadata import distribution, version
import json
from math import isclose, isfinite
import os
from pathlib import Path
from random import Random
from statistics import mean, median
import sys
from time import perf_counter
from typing import Callable

try:  # POSIX only; Windows imports this module via test_wheel_searches.
    from resource import RUSAGE_SELF, getrusage
except ImportError:
    getrusage = None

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
assert len(CONTROLS) == sum(len(module.MODELS) for module in MODULES) == 36

ORTOOLS_PACKAGES = ("ortools", "protobuf", "numpy", "pandas", "python-dateutil",
                    "absl-py", "immutabledict", "typing-extensions")
PACKAGES = {
    "cp_sat": ORTOOLS_PACKAGES,
    "cp_sat_balance": ORTOOLS_PACKAGES,
    "pyjobshop": ("pyjobshop", "matplotlib", "fjsplib", "psplib", "tqdm", "tomli",
                  *ORTOOLS_PACKAGES),
    "highs": ("highspy", "numpy"),
}


def hash_file(data):
    # hashlib.file_digest needs Python 3.11; the package supports 3.10.
    digest = sha256()
    for chunk in iter(lambda: data.read(1 << 20), b""):
        digest.update(chunk)
    return digest


def file_digest(files):
    digest = sha256()
    for name, path in sorted(files):
        digest.update(name.encode() + b"\0")
        with path.open("rb") as data:
            digest.update(hash_file(data).digest())
    return digest.hexdigest()


def package_digest(name):
    package = distribution(name)
    files = [(str(file), package.locate_file(file)) for file in package.files
             if str(file).endswith((".py", ".so", ".dll", ".dylib", "/METADATA"))
             or ".so." in str(file)]
    return file_digest(files)


def runtime_identity():
    with Path(sys.executable).open("rb") as executable:
        digest = hash_file(executable).hexdigest()
    return dict(executable_sha256=digest, version=sys.version,
                implementation=sys.implementation.name, platform=sys.platform)


def cp_sat(formulate, problem, start, seconds):
    from ortools.sat.python import cp_model

    class Improvements(cp_model.CpSolverSolutionCallback):
        def __init__(self):
            super().__init__()
            self.first = None
            self.last = None
            self.best = None

        def on_solution_callback(self):
            value = self.objective_value
            if self.first is None:
                self.first = perf_counter() - start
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
        first_witness_s=callback.first,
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
    row["native_check"] = True
    independent = control.inspect(problem, solution)
    if not isclose(independent, audit.objective, abs_tol=1e-6, rel_tol=1e-8):
        raise AssertionError((problem, audit, independent, row))
    row["independent_check"] = True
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
    # This process-wide high-water mark includes every previous arm.
    row["process_peak_rss_kib"] = getrusage(RUSAGE_SELF).ru_maxrss if getrusage else None
    row.update(native_check=None, independent_check=None)
    if row["solution"] is not None:
        row["native_check"] = False
        row["independent_check"] = False
    validation_start = perf_counter()
    try:
        objective = checked_objective(control, problem, row)
    except (AssertionError, ValueError) as error:
        row.update(objective=None, status_before_validation=row["status"],
                   stop_reason="invalid_witness", validation_error=str(error)[:1000])
        objective = None
    row["validation_elapsed_s"] = perf_counter() - validation_start
    # Missing native timestamps remain explicitly unavailable.
    row.setdefault("first_witness_s", None)
    if arm == "native":
        row["first_witness_s"] = row["stats"]["first_feasible_seconds"]
    return row if row["stop_reason"] == "invalid_witness" else finish_checked(row, arm, objective)


def finish_checked(row, arm, objective):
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
    if len(set(models)) != len(models) or len(set(args.seconds)) != len(args.seconds):
        raise SystemExit("Use distinct model names and budgets")
    if args.count <= 0 or any(not isfinite(x) or x <= 0 for x in args.seconds):
        raise SystemExit("Use positive case counts and finite positive budgets")
    if len({CONTROLS[name].backend for name in models}) != 1:
        raise SystemExit("Run one backend per process to isolate the solver libraries")
    args.output.parent.mkdir(parents=True, exist_ok=True)
    saved = read_records([args.output]) if args.output.exists() else {}
    if any(row["affinity"] != cpu for row in saved.values()):
        raise SystemExit("Resume on the original CPU or choose a new output file")
    build = scheduling_build()
    runtime = runtime_identity()
    if any(row.get("build") != build or row.get("wheel_sha256") != args.wheel_sha256
           or row.get("external_contract", {}).get("python") != runtime
           for row in saved.values()):
        raise SystemExit("Cannot resume with changed input or build; use a new output file")
    hashes = {name: package_digest(name) for name in PACKAGES[CONTROLS[models[0]].backend]}
    contract = file_digest((path.name, path) for path in Path(__file__).parent.glob("*.py")
                           if not path.name.startswith("test_"))
    pins = {pin: version(pin) for pin in ("scheduling-craft", *hashes)}
    external_contract = dict(code=contract, packages=hashes, python=runtime,
                             pins={pin: pins[pin] for pin in hashes},
                             threads={name: os.environ.get(name) for name in (
                                 "OMP_NUM_THREADS", "OPENBLAS_NUM_THREADS",
                                 "MKL_NUM_THREADS", "NUMEXPR_NUM_THREADS")})
    if any(row.get("external_contract") != external_contract or row.get("pins") != pins
           for row in saved.values()):
        raise SystemExit("Cannot resume with changed campaign or backend; use a new output file")
    reused = read_records(args.reuse_external)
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
            for seconds in args.seconds:
                for seed in range(args.first, args.first + args.count):
                    problem = control.generate(seed)
                    digest = problem_digest(problem)
                    methods = ["native", control.backend]
                    Random(seed).shuffle(methods)
                    for order, arm in enumerate(methods):
                        key = (name, seconds, seed, arm)
                        identity = dict(sha256=digest, max_moves=args.max_moves, pins=pins,
                                        build=build, external_contract=external_contract,
                                        pair_order=order, wheel_sha256=args.wheel_sha256)
                        if key in saved:
                            row = saved[key]
                            if any(row.get(field) != value for field, value in identity.items()):
                                raise SystemExit(f"Cannot resume with changed input or build {key}")
                            continue
                        donor = reused.get(key) if arm != "native" else None
                        reuse_fields = ("sha256", "max_moves", "external_contract", "pair_order")
                        if donor and donor["affinity"] == cpu and all(
                                donor.get(field) == identity[field] for field in reuse_fields
                        ) and donor["stop_reason"] != "invalid_witness":
                            row = donor | {"reused_from_build": donor["build"]}
                            checked_objective(control, problem, row)
                        else:
                            row = run_arm(control, problem, arm, seconds, args.max_moves)
                        record = row | identity | dict(
                            model=name, arm=arm, backend=control.backend, seed=seed,
                            seconds=seconds, affinity=cpu, scope=control.scope, maximize=control.maximize)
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


def scheduling_build():
    return {"package_sha256": package_digest("scheduling-craft"),
            "binary_sha256": sha256(Path(sc._native.__file__).read_bytes()).hexdigest()}


def verify(paths):
    rows = read_records(paths)
    schedules = invalid = 0
    build = scheduling_build()
    for (name, _, seed, _), row in rows.items():
        control = CONTROLS[name]
        problem = control.generate(seed)
        if row["sha256"] != problem_digest(problem):
            raise AssertionError(("generator digest mismatch", name, seed))
        if version("scheduling-craft") != row["pins"]["scheduling-craft"]:
            raise SystemExit("Use the same scheduling-craft version for validation")
        if row.get("build") != build:
            raise SystemExit("Use the original scheduling-craft binary and package for validation")
        if row["stop_reason"] == "invalid_witness":
            invalid += 1
        else:
            schedules += checked_objective(control, problem, row) is not None
    print(json.dumps(dict(records=len(rows), schedules=schedules, invalid_witnesses=invalid,
                          no_schedule=len(rows) - schedules)))


def summarize(paths):
    rows = read_records(paths)
    groups = sorted({(name, seconds) for name, seconds, _, _ in rows})
    for name, seconds in groups:
        group = {key[2:]: row for key, row in rows.items() if key[:2] == (name, seconds)}
        pairs = [row for (seed, arm), row in group.items() if arm == "native"
                 and (seed, row["backend"]) in group]
        wins = ties = losses = native_missing = external_missing = 0
        gaps, deltas = [], []
        for native in pairs:
            external = group[native["seed"], native["backend"]]
            if any(external.get(field) != native.get(field) for field in (
                    "sha256", "affinity", "pins", "max_moves", "build", "wheel_sha256",
                    "external_contract", "scope", "maximize")) or (
                    external.get("pair_order"), native.get("pair_order")) not in (
                        (0, 1), (1, 0), (None, None)):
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
            deltas.append(delta)
            gaps.append(0 if tied else delta / max(abs(b), 1))
        data = dict(model=name, seconds=seconds, paired=len(pairs),
                    unmatched_arms=len(group) - 2 * len(pairs), native_wins=wins,
                    ties=ties, native_losses=losses, native_missing=native_missing,
                    external_missing=external_missing, matched_witnesses=len(gaps),
                    mean_native_gap_percent=100 * mean(gaps) if gaps else None,
                    median_native_gap_percent=100 * median(gaps) if gaps else None,
                    max_native_gap_percent=100 * max(gaps) if gaps else None,
                    mean_raw_delta=mean(deltas) if deltas else None,
                    median_raw_delta=median(deltas) if deltas else None,
                    max_raw_delta=max(deltas, default=None))
        for arm in ("native", next(iter(group.values()))["backend"]):
            items = [row for (_, method), row in group.items() if method == arm]
            last = [row["last_improvement_s"] for row in items if row["last_improvement_s"] is not None]
            early = sum(
                (row["last_improvement_s"] if row["last_improvement_s"] is not None else
                 row.get("last_improvement_upper_s", float("inf"))) <= seconds / 10
                for row in items
            )
            first = [row["first_witness_s"] for row in items if row.get("first_witness_s") is not None]
            data[arm] = dict(rows=len(items), stops=Counter(row["stop_reason"] for row in items),
                             statuses=Counter(row["status"] for row in items),
                             timed_overruns=sum(row["elapsed_s"] > seconds for row in items),
                             process_peak_rss_kib=max((row.get("process_peak_rss_kib", 0)
                                                       for row in items), default=None),
                             median_first_witness_s=median(first) if first else None,
                             first_witness_count=len(first),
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
    cap = run.add_mutually_exclusive_group()
    cap.add_argument("--max-moves", type=int, default=1_000_000)
    cap.add_argument("--time-only", dest="max_moves", action="store_const", const=None)
    run.add_argument("--reuse-external", type=Path, nargs="+", default=[])
    run.add_argument("--wheel-sha256")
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
