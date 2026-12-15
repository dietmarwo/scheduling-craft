"""Single-CPU paired qualification for nonpreemptive flexible makespan."""
from __future__ import annotations

import argparse
from dataclasses import asdict
import hashlib
from importlib.metadata import version
from itertools import product
import json
import os
from pathlib import Path
from random import Random
import resource
from time import perf_counter

import scheduling_craft as sc


ABLATIONS = {
    "windows": ({"tight_windows": True}, {}),
    "processing": ({"processing": True}, {}),
    "presence": ({"processing": True, "linked_presence": True}, {}),
    "job-spans": ({"job_spans": True}, {}),
    "machine-load": ({"machine_load": True}, {}),
    "linearization": ({}, {"linearization_level": 2}),
    "ordering": ({"ordered_choices": True}, {"search_branching": "FIXED_SEARCH"}),
}


def generated_cases(namespace=610_000):
    dimensions = product((4, 6, 8), (2, 3), (2, 3), (False, True), (False, True), range(2))
    for index, (machines, ratio, modes, variable, concentrated, replicate) in enumerate(dimensions):
        seed = namespace + index
        rng = Random(seed)
        jobs = []
        for _ in range(machines * ratio):
            job = []
            for _ in range(machines):
                choices = rng.sample(range(machines), modes)
                if concentrated and 0 not in choices and rng.random() < 0.8:
                    choices[-1] = 0
                low, high = (1, 30) if variable else (8, 12)
                alternatives = [
                    {
                        "machine": machine,
                        "duration": rng.randint(low, high)
                        + (8 if concentrated and machine != 0 else 0),
                    }
                    for machine in sorted(choices)
                ]
                job.append({"alternatives": alternatives})
            jobs.append(job)
        yield {
            "id": f"generated-{seed}",
            "seed": seed,
            "size": machines,
            "ratio": ratio,
            "modes": modes,
            "variable": variable,
            "concentrated": concentrated,
            "replicate": replicate,
            "problem": asdict(sc.shop.Flexible(machines, jobs)),
        }


def public_cases(root):
    files = ("brandimarte/mk01", "brandimarte/mk02", "brandimarte/mk04",
             "brandimarte/mk06", "brandimarte/mk08", "brandimarte/mk10",
             "fattahi/sfjs01", "fattahi/mfjs01")
    for index, name in enumerate(files):
        source = root / f"{name}.json"
        raw = source.read_bytes()
        data = json.loads(raw)
        jobs = [[{"alternatives": [
            {"machine": alternative["machine"], "duration": alternative["processing"]}
            for alternative in operation
        ]} for operation in job] for job in data["jobs"]]
        problem = sc.shop.Flexible(data["machines"], jobs)
        sc.validate(problem)
        yield {
            "id": name,
            "seed": 630_000 + index,
            "size": problem.machine_count,
            "source_sha256": hashlib.sha256(raw).hexdigest(),
            "problem": asdict(problem),
        }


def model_fingerprint(data):
    payload = json.dumps(data, sort_keys=True, separators=(",", ":"))
    return hashlib.sha256(payload.encode()).hexdigest()


def pyjob_model(problem):
    import pyjobshop
    from pyjobshop.solvers.ortools.CPModel import CPModel

    model = pyjobshop.Model()
    machines = [model.add_machine() for _ in range(problem.machine_count)]
    for job in problem.jobs:
        order = model.add_job()
        previous = None
        for operation in job:
            task = model.add_task(job=order)
            for choice in operation["alternatives"]:
                model.add_mode(task, machines[choice["machine"]], duration=choice["duration"])
            if previous is not None:
                model.add_end_before_start(previous, task)
            previous = task
    model.set_objective(weight_makespan=1)
    data = model.data()
    return CPModel(data), data


def direct_model(problem):
    from ortools.sat.python import cp_model

    model = cp_model.CpModel()
    horizon = sum(max(choice["duration"] for choice in op["alternatives"])
                  for job in problem.jobs for op in job)
    calendars = [[] for _ in range(problem.machine_count)]
    rows = []
    for job in problem.jobs:
        previous = 0
        row = []
        for op in job:
            start = model.new_int_var(0, horizon, "")
            end = model.new_int_var(0, horizon, "")
            model.add(start >= previous)
            choices = []
            for choice in op["alternatives"]:
                machine = choice["machine"]
                selected = model.new_bool_var("")
                calendars[machine].append(
                    model.new_optional_interval_var(start, choice["duration"], end, selected, "")
                )
                choices.append((machine, selected))
            model.add_exactly_one(selected for _, selected in choices)
            row.append((start, end, choices))
            previous = end
        rows.append(row)
    for intervals in calendars:
        model.add_no_overlap(intervals)
    makespan = model.new_int_var(0, horizon, "")
    model.add_max_equality(makespan, [job[-1][1] for job in rows])
    model.minimize(makespan)
    return model, rows


def fragment(machine, start, end):
    return {"machine": machine, "fragments": [{"start": start, "end": end}]}


def cp_arm(problem, arm, deadline, seed, start):
    from ortools.sat.python import cp_model

    if arm == "pyjobshop":
        wrapped, _ = pyjob_model(problem)
        model = wrapped.model

        def extract(solver):
            tasks = iter(wrapped._convert_to_solution(solver).tasks)
            return [[fragment(t.resources[0], t.start, t.end)
                     for t in (next(tasks) for _ in job)] for job in problem.jobs]
    elif arm == "direct":
        model, rows = direct_model(problem)

        def extract(solver):
            return [
                [fragment(next(k for k, b in modes if solver.value(b)), solver.value(s), solver.value(e))
                 for s, e, modes in row]
                for row in rows
            ]

    else:
        from scheduling_craft import flexible_cp

        model_options, parameters = ABLATIONS[arm]
        options = {"tight_windows": False, **model_options}
        model, rows = flexible_cp._build(problem, **options)

        def extract(solver):
            return flexible_cp._extract(solver, rows)

        return run_cp(model, extract, deadline, seed, start, parameters)

    return run_cp(model, extract, deadline, seed, start)


def hybrid_arm(problem, deadline, seed, start):
    from scheduling_craft import flexible_cp

    remaining = max(0, deadline - perf_counter())
    native = sc.solve(problem, limits=sc.Limits(seconds=min(1.5, remaining), workers=1, seed=seed))
    checked = check_result(problem, native.solution, native.objective)
    native_elapsed = perf_counter() - start
    model, rows = flexible_cp._build(
        problem,
        tight_windows=False,
        ordered_choices=True,
        upper_bound=None if checked is None else int(checked),
    )
    if native.solution is not None:
        flexible_cp._hint(model, rows, native.solution)
    result = run_cp(model, lambda solver: flexible_cp._extract(solver, rows), deadline, seed,
                    start, {"search_branching": "FIXED_SEARCH"})
    if result["solution"] is None:
        result["solution"] = native.solution
        result["reported_objective"] = checked
    result["native_elapsed_s"] = native_elapsed
    result["native_objective"] = checked
    result["native_solution"] = native.solution
    result["first_feasible_s"] = native.stats.first_feasible_seconds
    return result


def run_cp(model, extract, deadline, seed, start, parameters=None):
    from ortools.sat.python import cp_model

    incumbents = []
    bounds = []

    class Recorder(cp_model.CpSolverSolutionCallback):
        def on_solution_callback(self):
            incumbents.append([perf_counter() - start, self.objective_value, self.best_objective_bound])

    solver = cp_model.CpSolver()
    solver.best_bound_callback = lambda bound: bounds.append([perf_counter() - start, bound])
    solver.parameters.num_workers = 1
    solver.parameters.random_seed = seed
    for key, value in (parameters or {}).items():
        setattr(solver.parameters, key, getattr(cp_model, value) if isinstance(value, str) else value)
    model_ready = perf_counter() - start
    solver.parameters.max_time_in_seconds = max(0, deadline - perf_counter())
    status = solver.solve(model, Recorder())
    if status == cp_model.MODEL_INVALID:
        raise ValueError(model.validate() or "CP-SAT rejected the model")
    feasible = status in (cp_model.FEASIBLE, cp_model.OPTIMAL)
    return {
        "solution": {"jobs": extract(solver)} if feasible else None,
        "reported_objective": solver.objective_value if feasible else None,
        "status": solver.status_name(status),
        "bound": solver.best_objective_bound,
        "conflicts": solver.num_conflicts,
        "branches": solver.num_branches,
        "model_variables": len(model.proto.variables),
        "model_constraints": len(model.proto.constraints),
        "model_ready_s": model_ready,
        "solver_s": solver.wall_time,
        "incumbents": incumbents,
        "bounds": bounds,
    }


def native_arm(problem, arm, deadline, seed, start):
    incumbent = None
    attempts = []
    first_feasible = None
    move_cap = 20_000_000 if arm == "native-20m" else sc.Limits().max_moves
    while deadline - perf_counter() > 0.002:
        attempt_seed = seed + len(attempts)
        result = sc.solve(
            problem,
            limits=sc.Limits(seconds=max(0, deadline - perf_counter()), max_moves=move_cap,
                             workers=1, seed=attempt_seed),
        )
        check_result(problem, result.solution, result.objective)
        attempts.append([perf_counter() - start, attempt_seed, result.objective, result.stats.moves])
        if result.solution is None:
            break
        if first_feasible is None:
            first_feasible = result.stats.first_feasible_seconds
        if incumbent is None or result.objective < incumbent.objective:
            incumbent = result
        if arm != "restart":
            break
    return {
        "solution": None if incumbent is None else incumbent.solution,
        "reported_objective": None if incumbent is None else incumbent.objective,
        "attempts": attempts,
        "first_feasible_s": first_feasible,
        "native_move_cap": move_cap,
    }


def check_result(problem, solution, claimed):
    if solution is None:
        if claimed is not None:
            raise ValueError("objective without a witness")
        return None
    audit = sc.check(problem, solution)
    if not audit.feasible or audit.objective != claimed:
        raise ValueError(f"invalid flexible witness or objective {claimed}: {audit}")
    if independent_makespan(problem, solution) != claimed:
        raise ValueError("independent checker disagrees with the reported flexible makespan")
    return audit.objective


def independent_makespan(problem, solution):
    calendars = [[] for _ in range(problem.machine_count)]
    if len(solution["jobs"]) != len(problem.jobs):
        raise ValueError("witness has the wrong number of jobs")
    for job, placements in zip(problem.jobs, solution["jobs"]):
        if len(job) != len(placements):
            raise ValueError("witness has the wrong number of operations")
        ready = 0
        for operation, placement in zip(job, placements):
            machine = placement["machine"]
            duration = next((a["duration"] for a in operation["alternatives"]
                             if a["machine"] == machine), None)
            if duration is None or len(placement["fragments"]) != 1:
                raise ValueError("witness uses an ineligible machine or fragmented operation")
            fragment = placement["fragments"][0]
            start, end = fragment["start"], fragment["end"]
            if type(start) is not int or type(end) is not int or start < ready or end - start != duration:
                raise ValueError("witness violates processing length or job order")
            calendars[machine].append((start, end))
            ready = end
    makespan = 0
    for intervals in calendars:
        ready = 0
        for start, end in sorted(intervals):
            if start < ready:
                raise ValueError("witness overlaps on a machine")
            ready = end
        makespan = max(makespan, ready)
    return makespan


def trial(case, arm, seconds, seed):
    problem = sc.shop.Flexible(**case["problem"])
    sc.validate(problem)
    start = perf_counter()
    if arm == "hybrid":
        result = hybrid_arm(problem, start + seconds, seed, start)
    elif arm in ("pyjobshop", "direct") or arm in ABLATIONS:
        result = cp_arm(problem, arm, start + seconds, seed, start)
    else:
        result = native_arm(problem, arm, start + seconds, seed, start)
    objective = check_result(problem, result["solution"], result["reported_objective"])
    elapsed = perf_counter() - start
    return {
        "id": case["id"],
        "size": case["size"],
        "problem_sha256": model_fingerprint(case["problem"]),
        "method": arm,
        "seconds": seconds,
        "elapsed_s": elapsed,
        "solver_seed": seed,
        "objective": objective,
        "cpu": sorted(os.sched_getaffinity(0)),
        "peak_rss_kib": resource.getrusage(resource.RUSAGE_SELF).ru_maxrss,
        **result,
    }


def main():
    parser = argparse.ArgumentParser()
    commands = parser.add_subparsers(dest="command", required=True)
    manifest = commands.add_parser("manifest")
    manifest.add_argument("output", type=Path)
    manifest.add_argument("--namespace", type=int, default=610_000)
    manifest.add_argument("--public-source", type=Path)
    run = commands.add_parser("run")
    run.add_argument("manifest", type=Path)
    run.add_argument("output", type=Path)
    run.add_argument("--arms", nargs="+", required=True,
                     choices=("pyjobshop", "direct", "restart", "native", "native-20m", "hybrid", *ABLATIONS))
    run.add_argument("--seconds", type=float, required=True)
    run.add_argument("--seed", type=int, default=41)
    run.add_argument("--shard", type=int, default=0)
    run.add_argument("--shards", type=int, default=1)
    args = parser.parse_args()

    if args.command == "manifest":
        cases = public_cases(args.public_source) if args.public_source else generated_cases(args.namespace)
        with args.output.open("x") as output:
            for case in cases:
                output.write(json.dumps(case, separators=(",", ":")) + "\n")
        return

    versions = {"scheduling-craft": version("scheduling-craft")}
    extension_hash = hashlib.sha256(Path(sc._native.__file__).read_bytes()).hexdigest()
    if "pyjobshop" in args.arms:
        import pyjobshop

        versions["pyjobshop"] = version("pyjobshop")
    if set(args.arms) & {"pyjobshop", "direct", "hybrid", *ABLATIONS}:
        from ortools.sat.python import cp_model

        versions["ortools"] = version("ortools")
    cases = [json.loads(line) for line in args.manifest.read_text().splitlines()]
    with args.output.open("x", buffering=1) as output:
        for case in cases[args.shard::args.shards]:
            order = args.arms.copy()
            Random(case["seed"] + 42).shuffle(order)
            for arm in order:
                row = trial(case, arm, args.seconds, args.seed)
                row["versions"] = versions
                row["native_extension_sha256"] = extension_hash
                output.write(json.dumps(row, separators=(",", ":")) + "\n")


if __name__ == "__main__":
    main()
